//! Window shell as in cadcraft: menu under the icon bar, start page (open, new,
//! recent files), the "How to use" window and the on-disk recent files list.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};

use crate::tools::Modify;
use crate::viewport::Mode;
use crate::{App, MenuAct, Pane};

/// Help text (docs/help.md), embedded into the binary.
const HELP: &str = include_str!("../../../docs/help.md");
const HELP_EN: &str = include_str!("../../../docs/help.en.md");
const HELP_ES: &str = include_str!("../../../docs/help.es.md");
const RECENT_MAX: usize = 12;
/// A sample offered by the start page: the first Bazis model in the local `example/` folder, if there is one.
fn sample() -> Option<PathBuf> {
    let mut models: Vec<PathBuf> = std::fs::read_dir("example")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "b3d"))
        .collect();
    models.sort();
    models.into_iter().next()
}

fn recent_file() -> Option<PathBuf> {
    Some(crate::settings::config_dir()?.join("recent.json"))
}

/// True for a drawing-workspace document; that module is hidden from the GUI for now.
fn is_drawing(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(cabinetcraft_core::design::DRAWING_EXT))
}

/// Recently opened and saved files (newest first), only those that still exist.
pub fn recent() -> Vec<PathBuf> {
    let Some(text) = recent_file().and_then(|f| std::fs::read_to_string(f).ok()) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<PathBuf>>(&text)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.exists() && !is_drawing(p))
        .collect()
}

/// Remember a file in "Recent".
pub fn remember(path: &Path) {
    if is_drawing(path) {
        return;
    }
    let Some(file) = recent_file() else { return };
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut list = recent();
    list.retain(|p| *p != path);
    list.insert(0, path);
    list.truncate(RECENT_MAX);
    let saved = file
        .parent()
        .map(std::fs::create_dir_all)
        .transpose()
        .and_then(|_| {
            cabinetcraft_core::write(
                &file,
                serde_json::to_string_pretty(&list).unwrap_or_default(),
            )
        });
    if let Err(e) = saved {
        eprintln!("[recent files] {}: {e}", file.display());
    }
}

/// Help line: **bold** and `code` inside plain text.
fn rich_line(ui: &mut egui::Ui, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    let body = ui.style().text_styles[&egui::TextStyle::Body].clone();
    let color = ui.visuals().text_color();
    let strong = ui.visuals().strong_text_color();
    let mut bold = false;
    for (k, part) in text.split("**").enumerate() {
        if k > 0 {
            bold = !bold;
        }
        for (j, piece) in part.split('`').enumerate() {
            let code = j % 2 == 1;
            let format = egui::TextFormat {
                font_id: if code {
                    egui::FontId::monospace(body.size)
                } else {
                    body.clone()
                },
                color: if bold {
                    strong
                } else if code {
                    Color32::from_rgb(0xf5, 0xd0, 0x8a)
                } else {
                    color
                },
                ..Default::default()
            };
            job.append(piece, 0.0, format);
        }
    }
    job.wrap.max_width = ui.available_width();
    ui.label(job);
}

/// Minimal docs/help.md markup: `#`/`##` headings, `-` and `1.` lists, paragraphs.
fn markdown(ui: &mut egui::Ui, text: &str) {
    for line in text.lines() {
        let t = line.trim_end();
        if let Some(h) = t.strip_prefix("## ") {
            ui.add_space(10.0);
            ui.label(RichText::new(h).heading().size(17.0));
        } else if let Some(h) = t.strip_prefix("# ") {
            ui.label(RichText::new(h).heading());
        } else if let Some(item) = t.strip_prefix("- ") {
            ui.horizontal_top(|ui| {
                ui.label("•");
                rich_line(ui, item);
            });
        } else if t
            .split_once(". ")
            .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            let (n, item) = t.split_once(". ").unwrap_or_default();
            ui.horizontal_top(|ui| {
                ui.label(format!("{n}."));
                rich_line(ui, item);
            });
        } else if t.is_empty() {
            ui.add_space(4.0);
        } else {
            rich_line(ui, t);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TabTarget {
    Start,
    Part(usize),
    Aux(crate::AuxKind),
}

impl App {
    /// Menu under the icon bar: everything the program has, as text.
    pub(crate) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let editable = self.session.is_some();
        let selected = !self.targets().is_empty();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(crate::i18n::t("Libraries"), |ui| {
                for kind in [crate::catalog::Kind::Materials, crate::catalog::Kind::Edges] {
                    if ui.button(crate::i18n::t(kind.title())).clicked() {
                        self.catalog.open = Some(kind);
                    }
                }
                ui.separator();
                if ui
                    .button(crate::i18n::t("Hardware…"))
                    .on_hover_text(crate::i18n::t(
                        "Hinges, drawer runners and handles with their price and drilling",
                    ))
                    .clicked()
                {
                    self.hardware_ui.enter();
                }
                if ui
                    .button(crate::i18n::t("Library folders…"))
                    .on_hover_text(crate::i18n::t(
                        "Folders scanned by the part library: add, remove and reindex",
                    ))
                    .clicked()
                {
                    self.library_folders = Some(crate::LibraryFolders::new());
                }
                if ui
                    .button(crate::i18n::t("Reindex library now"))
                    .on_hover_text(crate::i18n::t(
                        "Rebuild the part index from the folders; the files are not touched",
                    ))
                    .clicked()
                {
                    match cabinetcraft_core::partlib::Index::open()
                        .and_then(|mut index| index.reindex(&cabinetcraft_core::partlib::roots()))
                    {
                        Ok(stats) => {
                            self.status = crate::i18n::t(format!(
                                "Indexed {} parts and {} projects ({} unreadable)",
                                stats.parts, stats.projects, stats.skipped
                            ))
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                ui.separator();
                if ui
                    .button(crate::i18n::t("3D components…"))
                    .on_hover_text(crate::i18n::t(
                        "Appliances and other 3D component models: import GLB/glTF/OBJ and place them in a part or project",
                    ))
                    .clicked()
                {
                    self.components_open = true;
                }
                if ui.button(crate::i18n::t("Profiles…")).clicked() {
                    self.profiles_ui.open_library();
                }
                if ui
                    .button(crate::i18n::t("Manufacturing methods…"))
                    .clicked()
                {
                    self.method_list = cabinetcraft_core::design::methods::load();
                    self.method_default = cabinetcraft_core::design::methods::default_name();
                    self.methods = true;
                }
            });
            ui.menu_button(crate::i18n::t("File"), |ui| {
                if ui.button(crate::i18n::t("New…")).clicked() {
                    self.new_document();
                }
                if ui.button(crate::i18n::t("Open…")).clicked() {
                    self.open_dialog();
                }
                if ui
                    .button(crate::i18n::t("Open project (.cabprj)…"))
                    .clicked()
                {
                    self.open_project_dialog();
                }
                ui.menu_button(crate::i18n::t("Recent"), |ui| {
                    let list = recent();
                    if list.is_empty() {
                        ui.weak(crate::i18n::t("empty so far"));
                    }
                    for p in list {
                        if ui
                            .button(p.file_name().map_or_else(
                                || p.display().to_string(),
                                |f| f.to_string_lossy().into_owned(),
                            ))
                            .on_hover_text(p.display().to_string())
                            .clicked()
                        {
                            self.open(p);
                        }
                    }
                });
                ui.separator();
                if ui
                    .add_enabled(
                        editable,
                        egui::Button::new(crate::i18n::t("Save"))
                            .shortcut_text(self.settings.key_label("save")),
                    )
                    .clicked()
                {
                    self.save(false);
                }
                if ui
                    .add_enabled(editable, egui::Button::new(crate::i18n::t("Save as…")))
                    .clicked()
                {
                    self.save(true);
                }
                if ui
                    .add_enabled(
                        editable,
                        egui::Button::new(crate::i18n::t("Save to library…")),
                    )
                    .on_hover_text(crate::i18n::t(
                        "Save this cabinet into a library folder and index it for reuse",
                    ))
                    .clicked()
                {
                    self.save_to_library();
                }
                ui.menu_button(crate::i18n::t("Export"), |ui| {
                    for (what, label) in crate::EXPORTS {
                        if ui.button(crate::i18n::t(label)).clicked() {
                            self.export(what);
                        }
                    }
                });
                if !editable && ui.button(crate::i18n::t("Make editable")).clicked() {
                    self.make_editable();
                }
                ui.separator();
                if ui.button(crate::i18n::t("Exit")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(crate::i18n::t("Edit"), |ui| {
                if ui
                    .add_enabled(
                        self.can_undo(),
                        egui::Button::new(crate::i18n::t("Undo"))
                            .shortcut_text(self.settings.key_label("undo")),
                    )
                    .clicked()
                {
                    self.undo();
                }
                if ui
                    .add_enabled(
                        self.can_redo(),
                        egui::Button::new(crate::i18n::t("Redo"))
                            .shortcut_text(self.settings.key_label("redo")),
                    )
                    .clicked()
                {
                    self.redo();
                }
                ui.separator();
                if ui
                    .add_enabled(
                        editable && !self.delete_targets().is_empty(),
                        egui::Button::new(crate::i18n::t("Delete"))
                            .shortcut_text(self.settings.key_label("delete")),
                    )
                    .clicked()
                {
                    self.menu_apply(MenuAct::Delete);
                }
                if ui
                    .add(egui::Button::new(crate::i18n::t("Clear selection")).shortcut_text("Esc"))
                    .clicked()
                {
                    self.menu_apply(MenuAct::Deselect);
                }
                ui.separator();
                if ui.button(crate::i18n::t("Settings…")).clicked() {
                    self.drafting = true;
                }
            });
            ui.menu_button(crate::i18n::t("View"), |ui| {
                for (label, pane) in [
                    ("3D", Pane::Model),
                    ("Parts", Pane::Parts),
                    ("Cutting", Pane::Cut),
                ] {
                    if ui.button(crate::i18n::t(label)).clicked() {
                        self.show_pane(pane);
                    }
                }
                if ui.button(crate::i18n::t("Start")).clicked() {
                    self.start = true;
                    self.aux_tab = None;
                }
                ui.separator();
                for (label, yaw, pitch) in [
                    ("Front", 0.0, 0.0),
                    ("Left", 90.0, 0.0),
                    ("Top", 0.0, 89.9),
                    (
                        "Axonometric",
                        crate::viewport::Camera::AXON.0,
                        crate::viewport::Camera::AXON.1,
                    ),
                ] {
                    if ui
                        .button(crate::i18n::t(format!("Camera: {label}")))
                        .clicked()
                    {
                        self.viewport.set_view(yaw, pitch);
                        self.show_pane(Pane::Model);
                    }
                }
                if ui.button(crate::i18n::t("Zoom to fit")).clicked() {
                    self.viewport.refit();
                }
                ui.checkbox(&mut self.quad, crate::i18n::t("4 views"));
                if ui
                    .checkbox(&mut self.show_doors, crate::i18n::t("Doors and fronts"))
                    .changed()
                {
                    self.revision += 1;
                }
                // A panel pulled out into a window can't always be docked back by dragging.
                if ui.button(crate::i18n::t("Put the panels back")).clicked() {
                    self.layout = crate::default_layout();
                }
                ui.separator();
                for (mode, label) in Mode::ALL {
                    ui.radio_value(&mut self.viewport.mode, mode, crate::i18n::t(label));
                }
            });
            ui.menu_button(crate::i18n::t("Insert"), |ui| {
                let can_add = editable
                    && self.session.as_ref().is_some_and(|s| {
                        !s.project.materials.is_empty()
                            || !cabinetcraft_core::design::catalog::load_materials().is_empty()
                    });
                for (plane, label) in [
                    ("horizontal", "Shelf into an opening"),
                    ("vertical", "Partition into an opening"),
                    ("front", "Front panel into an opening"),
                    ("door", "Door into an opening"),
                    ("drawers", "Drawers into an opening"),
                ] {
                    if ui
                        .add_enabled(can_add, egui::Button::new(crate::i18n::t(label)))
                        .clicked()
                    {
                        self.toggle_fill(plane);
                    }
                }
                ui.separator();
                if ui
                    .button(crate::i18n::t("Hardware from the library…"))
                    .clicked()
                {
                    self.show_pane(Pane::Library);
                }
            });
            ui.menu_button(crate::i18n::t("Modify"), |ui| {
                for (m, label) in [
                    (Modify::Move, "Move"),
                    (Modify::Copy, "Copy"),
                    (Modify::Rotate, "Rotate"),
                    (Modify::Mirror, "Mirror"),
                    (Modify::MirrorCopy, "Mirror copy"),
                ] {
                    if ui
                        .add_enabled(
                            editable && selected,
                            egui::Button::new(crate::i18n::t(label)),
                        )
                        .clicked()
                    {
                        (self.fill, self.guiding) = (None, None);
                        self.modify = Some(m);
                    }
                }
                ui.separator();
                if ui
                    .add_enabled(
                        editable && selected,
                        egui::Button::new(crate::i18n::t("Group into block")),
                    )
                    .clicked()
                {
                    self.menu_apply(MenuAct::Block);
                }
                if ui
                    .add_enabled(
                        editable && selected,
                        egui::Button::new(crate::i18n::t("Explode")),
                    )
                    .clicked()
                {
                    self.menu_apply(MenuAct::Explode);
                }
            });
            ui.menu_button(crate::i18n::t("Utilities"), |ui| {
                if ui.button(crate::i18n::t("Model analysis")).clicked() {
                    self.analyze();
                }
                if ui
                    .add_enabled(
                        editable,
                        egui::Button::new(crate::i18n::t("Run a Bazis script…")),
                    )
                    .clicked()
                {
                    self.pick_script();
                }
            });
            ui.menu_button(crate::i18n::t("Help"), |ui| {
                if ui
                    .button(crate::i18n::t("Check for updates…"))
                    .clicked()
                {
                    self.updater.open_and_check(ui.ctx());
                }
                ui.separator();
                if ui
                    .button(crate::i18n::t("How to use the program"))
                    .clicked()
                {
                    self.help = true;
                }
                if ui.button(crate::i18n::t("About")).clicked() {
                    self.about = true;
                }
            });
        });
    }

    /// Document strip under the menu (like cadcraft's file tabs): "+" for a new project, "Start", the current project.
    pub(crate) fn doc_tabs(&mut self, ui: &mut egui::Ui) {
        let t = crate::theme::current();
        let r = ui.max_rect();
        let mut x = r.left() + 6.0;
        let plus = egui::Rect::from_min_size(egui::pos2(x, r.top() + 4.0), egui::vec2(18.0, 18.0));
        let resp = ui.interact(plus, ui.id().with("doc+"), egui::Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(plus, 2.0, t.control_hover());
        }
        ui.painter().text(
            plus.center(),
            egui::Align2::CENTER_CENTER,
            "+",
            egui::FontId::proportional(16.0),
            t.text(),
        );
        if resp.on_hover_text(crate::i18n::t("New document")).clicked() {
            self.new_document();
        }
        x += 26.0;
        // "Start", one tab per open part, then the open project, drawing and render. "*" means unsaved changes.
        // The empty project a launch starts with is not a document: it gets no tab while Start or a
        // project, drawing or render is on screen.
        let mut tabs: Vec<(String, TabTarget, f32)> =
            vec![(crate::i18n::t("Start"), TabTarget::Start, 110.0)];
        for i in 0..self.docs.len() {
            if self.doc_is_blank(i) && (self.start || self.aux_tab.is_some()) {
                continue;
            }
            let (title, dirty) = if i == self.active {
                (self.doc_title(), self.dirty)
            } else {
                (self.docs[i].title(), self.docs[i].dirty)
            };
            tabs.push((
                format!("{title}{}", if dirty { " *" } else { "" }),
                TabTarget::Part(i),
                180.0,
            ));
        }
        let mut aux = |kind: crate::AuxKind, name: &str, dirty: bool| {
            let label = match kind {
                crate::AuxKind::Project => "Project",
                crate::AuxKind::Drawing => "Drawing",
                crate::AuxKind::Render => "Render",
            };
            tabs.push((
                format!(
                    "{} — {name}{}",
                    crate::i18n::t(label),
                    if dirty { " *" } else { "" }
                ),
                TabTarget::Aux(kind),
                200.0,
            ));
        };
        if let Some(p) = &self.project {
            aux(crate::AuxKind::Project, &p.doc.name, p.dirty);
        }
        if let Some(d) = &self.drawing_doc {
            aux(crate::AuxKind::Drawing, &d.doc.name, d.dirty);
        }
        if let Some(r) = &self.render_doc {
            aux(crate::AuxKind::Render, &r.doc.name, r.dirty);
        }
        let (mut switch, mut close, mut aux_close, mut activate_aux) = (None, None, None, None);
        for (index, (label, target, w)) in tabs.into_iter().enumerate() {
            let tr = egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(w, r.height()));
            let resp = ui.interact(tr, ui.id().with(("doc", index)), egui::Sense::click());
            let active = match target {
                TabTarget::Start => self.start,
                TabTarget::Part(i) => !self.start && self.aux_tab.is_none() && i == self.active,
                TabTarget::Aux(kind) => !self.start && self.aux_tab == Some(kind),
            };
            let fill = if active {
                t.tab_active()
            } else if resp.hovered() {
                t.chrome()
            } else {
                t.chrome_dark()
            };
            ui.painter().rect_filled(tr, 0.0, fill);
            let closable = !matches!(target, TabTarget::Start);
            let text_w = if closable { w - 30.0 } else { w - 16.0 };
            let clip = ui.painter().with_clip_rect(egui::Rect::from_min_size(
                tr.min,
                egui::vec2(8.0 + text_w, tr.height()),
            ));
            clip.text(
                egui::pos2(tr.left() + 8.0, tr.center().y),
                egui::Align2::LEFT_CENTER,
                &label,
                egui::FontId::proportional(13.0),
                if active { t.text() } else { t.text_dim() },
            );
            if closable && (active || resp.hovered() || ui.rect_contains_pointer(tr)) {
                let cr = egui::Rect::from_center_size(
                    egui::pos2(tr.right() - 12.0, tr.center().y),
                    egui::vec2(14.0, 14.0),
                );
                let cresp = ui.interact(cr, ui.id().with(("docx", index)), egui::Sense::click());
                if cresp.hovered() {
                    ui.painter().rect_filled(cr, 2.0, t.control_hover());
                }
                ui.painter().text(
                    cr.center(),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    egui::FontId::proportional(14.0),
                    t.text(),
                );
                if cresp.on_hover_text(crate::i18n::t("Close")).clicked() {
                    match target {
                        TabTarget::Part(i) => close = Some(i),
                        TabTarget::Aux(kind) => aux_close = Some(kind),
                        TabTarget::Start => {}
                    }
                }
            }
            ui.painter()
                .vline(tr.right(), tr.y_range(), egui::Stroke::new(1.0, t.border()));
            if resp.on_hover_text(label.clone()).clicked() {
                match target {
                    TabTarget::Start => {
                        self.start = true;
                        self.aux_tab = None;
                    }
                    TabTarget::Part(i) => switch = Some(i),
                    TabTarget::Aux(kind) => activate_aux = Some(kind),
                }
            }
            x += w;
        }
        if let Some(i) = close {
            // Closing a part tab does not hide an open project, drawing or render.
            self.request_close(i);
        } else if let Some(kind) = aux_close {
            self.aux_close = Some(kind);
        } else if let Some(i) = switch {
            self.aux_tab = None;
            self.switch_doc(i);
        } else if let Some(kind) = activate_aux {
            self.aux_tab = Some(kind);
            self.start = false;
        }
    }

    /// The unsaved-changes question for a project, drawing or render tab.
    pub(crate) fn aux_close_window(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.aux_close else { return };
        let (title, dirty) = match kind {
            crate::AuxKind::Project => self
                .project
                .as_ref()
                .map(|s| (s.doc.name.clone(), s.dirty))
                .unwrap_or_default(),
            crate::AuxKind::Drawing => self
                .drawing_doc
                .as_ref()
                .map(|s| (s.doc.name.clone(), s.dirty))
                .unwrap_or_default(),
            crate::AuxKind::Render => self
                .render_doc
                .as_ref()
                .map(|s| (s.doc.name.clone(), s.dirty))
                .unwrap_or_default(),
        };
        if !dirty {
            self.close_aux(kind);
            return;
        }
        let mut action = 0;
        egui::Window::new(crate::i18n::t("Unsaved changes"))
            .id(egui::Id::new("aux_close_window"))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(crate::i18n::t(format!("Save changes to “{title}”?")));
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Save")).clicked() {
                        action = 1;
                    }
                    if ui.button(crate::i18n::t("Don't save")).clicked() {
                        action = 2;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        action = 3;
                    }
                });
            });
        match action {
            1 => {
                match kind {
                    crate::AuxKind::Project => {
                        if let Some(s) = &mut self.project {
                            s.save();
                        }
                    }
                    crate::AuxKind::Drawing => {
                        if let Some(s) = &mut self.drawing_doc {
                            s.save();
                        }
                    }
                    crate::AuxKind::Render => {
                        if let Some(s) = &mut self.render_doc {
                            s.save();
                        }
                    }
                }
                let saved = match kind {
                    crate::AuxKind::Project => self.project.as_ref().is_none_or(|s| !s.dirty),
                    crate::AuxKind::Drawing => self.drawing_doc.as_ref().is_none_or(|s| !s.dirty),
                    crate::AuxKind::Render => self.render_doc.as_ref().is_none_or(|s| !s.dirty),
                };
                if saved {
                    self.close_aux(kind);
                }
            }
            2 => self.close_aux(kind),
            3 => {
                // Cancel keeps the program open when the prompt came from closing the window.
                self.aux_close = None;
                self.quitting = false;
            }
            _ => {}
        }
    }

    fn close_aux(&mut self, kind: crate::AuxKind) {
        match kind {
            crate::AuxKind::Project => self.project = None,
            crate::AuxKind::Drawing => self.drawing_doc = None,
            crate::AuxKind::Render => self.render_doc = None,
        }
        if self.aux_tab == Some(kind) {
            self.aux_tab = None;
        }
        self.aux_close = None;
    }

    /// Full-window start page, as in cadcraft: title and framed buttons on the left, recent files on the right.
    pub(crate) fn start_page(&mut self, ui: &mut egui::Ui) {
        let t = crate::theme::current();
        let r = ui.max_rect();
        let p = ui.painter().clone();
        let left = egui::Rect::from_min_size(r.min, egui::vec2(300.0, r.height()));
        p.rect_filled(left, 0.0, t.chrome_dark());
        p.rect_filled(
            egui::Rect::from_min_max(egui::pos2(left.right(), r.top()), r.max),
            0.0,
            t.chrome(),
        );
        p.text(
            egui::pos2(left.left() + 34.0, left.top() + 70.0),
            egui::Align2::LEFT_CENTER,
            "CabinetCraft",
            egui::FontId::proportional(28.0),
            t.text(),
        );
        p.text(
            egui::pos2(left.left() + 34.0, left.top() + 98.0),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t(format!("Version {}", env!("CARGO_PKG_VERSION"))),
            egui::FontId::proportional(12.0),
            t.text_faint(),
        );
        let sample = sample();
        let mut y = left.top() + 140.0;
        let mut action = None;
        let mut buttons = vec![("Open…", "open"), ("New", "new")];
        if sample.is_some() {
            buttons.push(("Open a sample", "sample"));
        }
        buttons.push(("How to use", "help"));
        for (label, cmd) in buttons {
            let br = egui::Rect::from_min_size(
                egui::pos2(left.left() + 34.0, y),
                egui::vec2(220.0, 34.0),
            );
            let resp = ui.interact(br, ui.id().with(("start", cmd)), egui::Sense::click());
            p.rect_stroke(
                br,
                2.0,
                egui::Stroke::new(
                    1.0,
                    if resp.hovered() {
                        t.text()
                    } else {
                        t.text_dim()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            p.text(
                egui::pos2(br.left() + 16.0, br.center().y),
                egui::Align2::LEFT_CENTER,
                crate::i18n::t(label),
                egui::FontId::proportional(14.0),
                t.text(),
            );
            if resp.clicked() {
                action = Some(cmd);
            }
            y += 44.0;
        }
        let main = egui::Rect::from_min_max(egui::pos2(left.right() + 36.0, r.top() + 40.0), r.max);
        p.text(
            main.min,
            egui::Align2::LEFT_TOP,
            crate::i18n::t("Recent"),
            egui::FontId::proportional(22.0),
            t.text(),
        );
        let list = recent();
        let mut open = None;
        let mut y = main.top() + 44.0;
        for (i, path) in list.iter().enumerate() {
            let row = egui::Rect::from_min_size(
                egui::pos2(main.left(), y),
                egui::vec2((r.right() - main.left() - 36.0).clamp(0.0, 640.0), 42.0),
            );
            let resp = ui.interact(row, ui.id().with(("recent", i)), egui::Sense::click());
            if resp.hovered() {
                p.rect_filled(row, 2.0, t.control_hover().gamma_multiply(0.5));
            }
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |f| f.to_string_lossy().into_owned(),
            );
            let dir = path
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            let clip = p.with_clip_rect(row.shrink(2.0));
            clip.text(
                egui::pos2(row.left() + 10.0, row.top() + 13.0),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(14.0),
                t.text(),
            );
            clip.text(
                egui::pos2(row.left() + 10.0, row.top() + 30.0),
                egui::Align2::LEFT_CENTER,
                dir,
                egui::FontId::proportional(12.0),
                t.text_faint(),
            );
            if resp.on_hover_text(path.display().to_string()).clicked() {
                open = Some(path.clone());
            }
            y += 46.0;
            if y > r.bottom() {
                break;
            }
        }
        if list.is_empty() {
            p.text(
                main.center(),
                egui::Align2::CENTER_CENTER,
                crate::i18n::t("There is nothing here yet."),
                egui::FontId::proportional(18.0),
                t.text(),
            );
            p.text(
                main.center() + egui::vec2(0.0, 26.0),
                egui::Align2::CENTER_CENTER,
                crate::i18n::t("To get started, create or open a project."),
                egui::FontId::proportional(14.0),
                t.text_dim(),
            );
        }
        ui.allocate_rect(r, egui::Sense::hover());
        if let Some(path) = open {
            self.open(path);
        }
        match action {
            Some("open") => self.open_dialog(),
            Some("new") => {
                self.new_document();
            }
            Some("sample") => {
                if let Some(s) = sample {
                    self.open(s);
                }
            }
            Some("help") => self.help = true,
            _ => {}
        }
    }

    /// File -> Export -> Render settings: output size, view, shadows and ceiling.
    pub(crate) fn render_settings_window(&mut self, ctx: &egui::Context) {
        let before = self.settings.render.clone();
        let mut open = self.render_settings;
        let mut render_one = false;
        let mut render_three = false;
        let mut blender_dialog = false;
        egui::Window::new(crate::i18n::t("Render settings"))
            .id(egui::Id::new("render_settings_window"))
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading(crate::i18n::t("Resolution"));
                let r = &mut self.settings.render;
                for (w, h, label) in [
                    (1600, 1000, "1600 × 1000"),
                    (2000, 1250, "2000 × 1250"),
                    (2400, 1500, "2400 × 1500"),
                ] {
                    if ui.radio(r.width == w && r.height == h, label).clicked() {
                        r.width = w;
                        r.height = h;
                    }
                }
                ui.separator();
                ui.heading(crate::i18n::t("View"));
                for (view, label) in [
                    (crate::settings::RenderView::ThreeQuarter, "3/4 view"),
                    (crate::settings::RenderView::Front, "Front view"),
                    (crate::settings::RenderView::Detail, "Detail view"),
                ] {
                    ui.radio_value(&mut r.view, view, crate::i18n::t(label));
                }
                ui.add_enabled_ui(r.view != crate::settings::RenderView::Front, |ui| {
                    ui.checkbox(&mut r.custom_angle, crate::i18n::t("Custom yaw / pitch"));
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Yaw"));
                        ui.add(egui::DragValue::new(&mut r.yaw).speed(1.0).range(-180.0..=180.0).suffix("°"));
                        ui.label(crate::i18n::t("Pitch"));
                        ui.add(egui::DragValue::new(&mut r.pitch).speed(1.0).range(-85.0..=85.0).suffix("°"));
                    });
                });
                ui.separator();
                ui.heading(crate::i18n::t("Scene"));
                ui.checkbox(&mut r.shadows, crate::i18n::t("Shadows"));
                ui.checkbox(&mut r.ceiling, crate::i18n::t("Ceiling"));
                ui.weak(crate::i18n::t(
                    "The 2 mm gap between doors is the project geometry; the render only improves its readability.",
                ));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Render image")).clicked() {
                        render_one = true;
                    }
                    if ui.button(crate::i18n::t("Render 3 views")).clicked() {
                        render_three = true;
                    }
                    if ui.button(crate::i18n::t("Render with Blender…")).clicked() {
                        blender_dialog = true;
                    }
                });
                ui.weak(crate::i18n::t(
                    "3 views writes <project>-34.png, <project>-front.png and <project>-detail.png next to the project.",
                ));
                ui.separator();
                ui.heading(crate::i18n::t("Bloodshot renderer"));
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Worker command"));
                    ui.add(
                        egui::TextEdit::singleline(&mut r.blood.command)
                            .desired_width(340.0)
                            .hint_text(crate::i18n::t("worker binary or wrapper script (optional)")),
                    );
                });
                ui.weak(crate::i18n::t(
                    "Saved as render.blood.command in settings.json; CABINETCRAFT_BLOODSHOT overrides it. File → Export has Render with Blood (PNG) and Animar con Blood….",
                ));
                ui.separator();
                ui.heading(crate::i18n::t("Blender renderer"));
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Blender executable"));
                    ui.add(
                        egui::TextEdit::singleline(&mut r.blender.command)
                            .desired_width(340.0)
                            .hint_text(crate::i18n::t("blender executable or command (auto-detected when empty)")),
                    );
                });
                ui.weak(crate::i18n::t(
                    "Saved as render.blender.command in settings.json; CABINETCRAFT_BLENDER overrides it. File → Export → Render with Blender… opens the Cycles dialog with draft preview, final render and views.",
                ));
            });
        self.render_settings = open;
        if self.settings.render != before {
            self.settings.save();
        }
        if render_one {
            self.render_image();
        }
        if render_three {
            self.render_three_views();
        }
        if blender_dialog {
            self.open_blender_dialog();
        }
    }

    /// The "How to use" and "About" windows.
    pub(crate) fn help_windows(&mut self, ctx: &egui::Context) {
        let before = self.settings.grid;
        let updates_before = self.settings.check_updates;
        let mut open = self.drafting;
        let mut language = None;
        egui::Window::new(crate::i18n::t("Settings")).id(egui::Id::new("settings_window")).open(&mut open).resizable(false).show(ctx, |ui| {
            ui.heading(crate::i18n::t("Appearance"));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Theme"));
                let installed = self.settings.installed_themes.clone();
                egui::ComboBox::from_id_salt("theme_choice").selected_text(self.settings.theme_name.clone()).show_ui(ui, |ui| {
                    for (id, label, tokens) in crate::theme::builtins() {
                        if ui.selectable_label(self.settings.theme == id, label).clicked() {
                            self.settings.theme = id.into();
                            self.settings.theme_name = label.into();
                            self.settings.custom_theme = None;
                            crate::theme::set_current(tokens);
                            crate::theme::apply(ctx);
                            self.settings.save();
                        }
                    }
                    if !installed.is_empty() {
                        ui.separator();
                    }
                    for theme in &installed {
                        if ui.selectable_label(self.settings.theme == theme.id, &theme.name).clicked() {
                            self.settings.theme = theme.id.clone();
                            self.settings.theme_name = theme.name.clone();
                            self.settings.custom_theme = None;
                            crate::theme::set_current(theme.tokens);
                            crate::theme::apply(ctx);
                            self.settings.save();
                        }
                    }
                    if let Some(tokens) = self.settings.custom_theme {
                        ui.separator();
                        if ui.selectable_label(self.settings.theme == "custom", crate::i18n::t("Custom")).clicked() {
                            self.settings.theme = "custom".into();
                            self.settings.theme_name = crate::i18n::t("Custom");
                            crate::theme::set_current(tokens);
                            crate::theme::apply(ctx);
                            self.settings.save();
                        }
                    }
                });
                if self.settings.theme.starts_with("installed:")
                    && ui.button(crate::i18n::t("Remove theme")).clicked()
                {
                    let current = self.settings.theme.clone();
                    self.settings.installed_themes.retain(|t| t.id != current);
                    let dark = crate::theme::Tokens::dark();
                    crate::theme::set_current(dark);
                    crate::theme::apply(ctx);
                    self.settings.theme = "cabinetcraft-dark".into();
                    self.settings.theme_name = "CabinetCraft Dark".into();
                    self.settings.save();
                }
                if ui.button(crate::i18n::t("Theme store")).clicked() {
                    self.theme_store.open();
                }
            });
            ui.weak(crate::i18n::t("The selected theme is saved automatically."));
            egui::CollapsingHeader::new(crate::i18n::t("Edit colours")).show(ui, |ui| {
                let mut tokens = crate::theme::current();
                let mut changed = false;
                egui::Grid::new("theme_colours").num_columns(2).striped(true).show(ui, |ui| {
                    macro_rules! colour {
                        ($label:expr, $field:ident) => {
                            ui.label(crate::i18n::t($label));
                            if ui.color_edit_button_srgb(&mut tokens.$field).changed() {
                                changed = true;
                            }
                            ui.end_row();
                        };
                    }
                    colour!("Bars", chrome);
                    colour!("Deep bars", chrome_dark);
                    colour!("Panels", panel);
                    colour!("Active tab", tab_active);
                    colour!("Controls", control);
                    colour!("Hover", control_hover);
                    colour!("Borders", border);
                    colour!("Text", text);
                    colour!("Dim text", text_dim);
                    colour!("Faint text", text_faint);
                    colour!("Accent", accent);
                    colour!("Fields", field);
                    colour!("Viewport", viewport);
                    colour!("Grid", grid);
                    colour!("Grid major", grid_major);
                });
                if ui.checkbox(&mut tokens.dark, crate::i18n::t("Dark theme")).changed() {
                    changed = true;
                }
                if changed {
                    crate::theme::set_current(tokens);
                    crate::theme::apply(ctx);
                    self.settings.theme = "custom".into();
                    self.settings.theme_name = crate::i18n::t("Custom");
                    self.settings.custom_theme = Some(tokens);
                    self.settings.save();
                }
                if ui.button(crate::i18n::t("Reset to CabinetCraft Dark")).clicked() {
                    let t = crate::theme::Tokens::dark();
                    crate::theme::set_current(t);
                    crate::theme::apply(ctx);
                    self.settings.theme = "cabinetcraft-dark".into();
                    self.settings.theme_name = "CabinetCraft Dark".into();
                    self.settings.custom_theme = None;
                    self.settings.save();
                }
            });
            ui.separator();
            ui.heading(crate::i18n::t("Language"));
            ui.horizontal(|ui| {
                // Each language by its own name, whatever the current one.
                for (code, label) in [("en", "English".to_string()), ("ru", cabinetcraft_core::i18n::ru("Russian")), ("es", "Español".to_string())] {
                    if ui.radio(self.settings.language == code, label).clicked() {
                        language = Some(code);
                    }
                }
            });
            ui.separator();
            ui.heading(crate::i18n::t("Updates"));
            ui.checkbox(
                &mut self.settings.check_updates,
                crate::i18n::t("Check for updates on startup"),
            );
            ui.weak(crate::i18n::t(
                "The app checks GitHub for a newer version when it starts.",
            ));
            ui.separator();
            ui.heading(crate::i18n::t("AI assistant"));
            if ui.button(crate::i18n::t("Configure AI connectors…")).clicked() {
                self.assistant.open_settings();
            }
            ui.weak(crate::i18n::t("Connectors, tokens and the chat panel are configured in the AI settings."));
            ui.heading(crate::i18n::t("Interface scale"));
            ui.horizontal(|ui| {
                for scale in [0.75, 1.0, 1.25, 1.5, 2.0] {
                    if ui.radio(self.settings.scale == scale, format!("{}%", scale * 100.0)).clicked() {
                        self.settings.scale = scale;
                        ctx.set_zoom_factor(scale);
                        self.settings.save();
                    }
                }
            });
            ui.separator();
            let g = &mut self.settings.grid;
            ui.heading(crate::i18n::t("Grid"));
            ui.checkbox(&mut g.on, crate::i18n::t("Grid on"));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Grid spacing"));
                ui.add(egui::DragValue::new(&mut g.step).speed(1.0).range(1.0..=1000.0).suffix(crate::i18n::t(" mm")));
                ui.label(crate::i18n::t("Major line every"));
                ui.add(egui::DragValue::new(&mut g.major).range(1..=100));
            });
            ui.weak(crate::i18n::t("When zoomed out the spacing grows 5× so lines do not merge."));
            ui.separator();
            ui.heading(crate::i18n::t("Hotkeys"));
            // Waiting for a new shortcut: Esc cancels, Backspace unbinds the key.
            if let Some(id) = self.key_capture {
                let hit = ui.input_mut(|i| {
                    let found = i.events.iter().find_map(|e| match e {
                        egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                        _ => None,
                    });
                    i.events.retain(|e| !matches!(e, egui::Event::Key { .. }));
                    found
                });
                match hit {
                    Some((egui::Key::Escape, _)) => self.key_capture = None,
                    Some((egui::Key::Backspace, _)) => {
                        self.settings.keys.insert(id.into(), String::new());
                        self.key_capture = None;
                        self.settings.save();
                    }
                    Some((key, mods)) => {
                        self.settings.keys.insert(id.into(), crate::keys::format(mods, key));
                        self.key_capture = None;
                        self.settings.save();
                    }
                    None => {}
                }
            }
            egui::Grid::new("hotkeys").num_columns(3).striped(true).show(ui, |ui| {
                for (id, title, _) in crate::keys::ACTIONS {
                    ui.label(crate::i18n::t(title));
                    let label = self.settings.key_label(id);
                    let text = if self.key_capture == Some(id) {
                        crate::i18n::t("press a combination…")
                    } else if label.is_empty() {
                        crate::i18n::t("not set")
                    } else {
                        label.clone()
                    };
                    if ui.selectable_label(self.key_capture == Some(id), text).on_hover_text(crate::i18n::t("Click and press a new combination. Esc cancels, Backspace clears")).clicked() {
                        self.key_capture = Some(id);
                    }
                    let twin = crate::keys::ACTIONS.iter().find(|(o, ..)| o != id && !label.is_empty() && self.settings.key_label(o) == label);
                    match twin {
                        Some((_, other, _)) => ui.colored_label(egui::Color32::from_rgb(230, 90, 80), crate::i18n::t(format!("same as “{other}”"))),
                        None => ui.label(""),
                    };
                    ui.end_row();
                }
            });
            if ui.button(crate::i18n::t("Reset all keys")).clicked() {
                self.settings.keys.clear();
                self.settings.save();
            }
        });
        if !open {
            self.key_capture = None;
        }
        self.drafting = open;
        if let Some(code) = language {
            self.settings.language = code.into();
            crate::i18n::set_language(code);
            self.settings.save();
        }
        if self.settings.grid != before || self.settings.check_updates != updates_before {
            self.settings.save();
        }
        egui::Window::new(crate::i18n::t("How to use CabinetCraft"))
            .open(&mut self.help)
            .default_size([620.0, 640.0])
            .vscroll(true)
            .show(ctx, |ui| {
                markdown(
                    ui,
                    match crate::i18n::language() {
                        crate::i18n::Lang::En => HELP_EN,
                        crate::i18n::Lang::Ru => HELP,
                        crate::i18n::Lang::Es => HELP_ES,
                    },
                );
            });
        egui::Window::new(crate::i18n::t("About")).open(&mut self.about).resizable(false).collapsible(false).show(ctx, |ui| {
            ui.heading("CabinetCraft");
            ui.label(crate::i18n::t(format!("Version {}", env!("CARGO_PKG_VERSION"))));
            ui.label(crate::i18n::t("Cabinet furniture design compatible with Bazis-Mebelshchik: .b3d, XML for BAZIS-Cutting, cutting maps, specification."));
            ui.weak(crate::i18n::t("Icons and window shell follow cadcraft (storytold), see NOTICE.md."));
        });
    }
}
