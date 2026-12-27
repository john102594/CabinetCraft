//! Several open projects (like drawing tabs in cadcraft): each has its own project, file,
//! selection and unsaved-changes flag. The active one lives in `App` fields, the others in `App::docs`.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cabinetcraft_core::design::{Project, Session};
use cabinetcraft_core::job::Job;

use crate::{App, Sel};

/// Fresh instance id for a document; unsaved parts key their chat by it so closing or replacing a
/// tab, or restarting the app, never inherits an old conversation.
pub(crate) fn next_unsaved_id() -> u64 {
    static SEED: OnceLock<u64> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seed = *SEED.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        nanos ^ (u64::from(std::process::id()) << 32)
    });
    seed.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed) + 1)
}

/// An inactive document.
pub struct Doc {
    pub session: Option<Session>,
    pub job: Job,
    pub path: Option<PathBuf>,
    /// Instance identity of this document while it has no file path.
    pub unsaved_id: u64,
    pub selection: Vec<Sel>,
    pub furniture_sel: Option<u32>,
    pub card: usize,
    pub dirty: bool,
    pub hidden: std::collections::HashSet<Sel>,
}

impl Doc {
    pub fn empty() -> Doc {
        Doc {
            session: Some(Session::new(Project::new(&crate::i18n::t("New project")))),
            job: Job::from_project(Project::new(&crate::i18n::t("New project"))),
            path: None,
            unsaved_id: next_unsaved_id(),
            selection: Vec::new(),
            furniture_sel: None,
            card: 0,
            dirty: false,
            hidden: Default::default(),
        }
    }

    /// Name for the tab.
    pub fn title(&self) -> String {
        self.session
            .as_ref()
            .map_or_else(|| self.job.name.clone(), |s| s.project.name.clone())
    }

    /// Nothing was added and nothing was saved: there is no document to show in the tab strip yet.
    pub fn is_blank(&self) -> bool {
        !self.dirty
            && self.path.is_none()
            && self
                .session
                .as_ref()
                .is_some_and(|s| no_content(&s.project))
    }
}

/// A project with nothing built yet. The tab strip checks this every frame, so it reads no files:
/// the materials and edge bandings copied from the library on creation don't count as a document.
fn no_content(p: &Project) -> bool {
    p.objects.is_empty()
        && p.cabinets.is_empty()
        && p.corners.is_empty()
        && p.countertops.is_empty()
        && p.sliding.is_empty()
}

/// A project with no work in it: nothing built and no material added by hand either.
fn blank_project(p: &Project) -> bool {
    if !no_content(p) {
        return false;
    }
    if p.materials.is_empty() && p.edges.is_empty() {
        return true;
    }
    let (materials, edges) = (
        cabinetcraft_core::design::catalog::load_materials(),
        cabinetcraft_core::design::catalog::load_edges(),
    );
    p.materials.iter().all(|m| materials.contains(m)) && p.edges.iter().all(|e| edges.contains(e))
}

/// What to ask before closing a tab with unsaved changes.
pub struct CloseAsk {
    pub index: usize,
    pub title: String,
}

impl App {
    /// Swap the active document (`App` fields) with `doc`.
    pub(crate) fn swap_doc(&mut self, doc: &mut Doc) {
        std::mem::swap(&mut self.session, &mut doc.session);
        std::mem::swap(&mut self.job, &mut doc.job);
        std::mem::swap(&mut self.path, &mut doc.path);
        std::mem::swap(&mut self.unsaved_id, &mut doc.unsaved_id);
        std::mem::swap(&mut self.selection, &mut doc.selection);
        std::mem::swap(&mut self.furniture_sel, &mut doc.furniture_sel);
        std::mem::swap(&mut self.card, &mut doc.card);
        std::mem::swap(&mut self.dirty, &mut doc.dirty);
        std::mem::swap(&mut self.hidden, &mut doc.hidden);
        self.object_sel = None;
    }

    /// Make document `i` active (in `docs` the active one is a placeholder in its slot).
    pub(crate) fn switch_doc(&mut self, i: usize) {
        if i == self.active || i >= self.docs.len() {
            // The tab of the initial blank project also leaves the start page: seed it like a new one.
            if self.start && i == self.active && self.current_is_blank() {
                self.seed_library();
            }
            self.start = false;
            return;
        }
        let mut cur = std::mem::replace(&mut self.docs[i], Doc::empty());
        self.swap_doc(&mut cur);
        // `cur` now holds the former active one; put it back in its slot.
        self.docs[self.active] = cur;
        self.active = i;
        self.after_switch();
    }

    /// A new document in a tab.
    pub(crate) fn add_doc(&mut self, mut doc: Doc) {
        self.swap_doc(&mut doc);
        self.docs[self.active] = doc;
        self.docs.push(Doc::empty());
        self.active = self.docs.len() - 1;
        self.after_switch();
    }

    /// The current document is empty and unsaved, so a file being opened can replace it.
    /// Materials and edge bandings that only came from the library (a project seeded on creation)
    /// don't count as work.
    pub(crate) fn current_is_blank(&self) -> bool {
        !self.dirty
            && self.path.is_none()
            && self
                .session
                .as_ref()
                .is_some_and(|s| blank_project(&s.project))
    }

    /// Document `i` is an empty unsaved project: the tab strip does not show it as an open document.
    pub(crate) fn doc_is_blank(&self, i: usize) -> bool {
        if i == self.active {
            !self.dirty
                && self.path.is_none()
                && self
                    .session
                    .as_ref()
                    .is_some_and(|s| no_content(&s.project))
        } else {
            self.docs.get(i).is_some_and(Doc::is_blank)
        }
    }

    /// Close tab `i` (without asking); closing the last one leaves an empty project.
    pub(crate) fn close_doc(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if self.docs.len() == 1 {
            if self.path.is_none() {
                let key = crate::assistant::unsaved_part_key(self.unsaved_id);
                self.assistant.discard_doc(&key);
            }
            let mut blank = Doc::empty();
            self.swap_doc(&mut blank);
            self.after_switch();
            // An open project, drawing or render stays in front: only with nothing else to show does the start page come back.
            self.start = self.aux_tab.is_none();
            return;
        }
        if i == self.active {
            if self.path.is_none() {
                let key = crate::assistant::unsaved_part_key(self.unsaved_id);
                self.assistant.discard_doc(&key);
            }
            let next = if i + 1 < self.docs.len() {
                i + 1
            } else {
                i - 1
            };
            self.switch_doc(next);
        } else if self.docs[i].path.is_none() {
            let key = crate::assistant::unsaved_part_key(self.docs[i].unsaved_id);
            self.assistant.discard_doc(&key);
        }
        self.docs.remove(i);
        if self.active > i {
            self.active -= 1;
        }
    }

    /// Close, asking first if there are unsaved changes.
    pub(crate) fn request_close(&mut self, i: usize) {
        let (dirty, title) = if i == self.active {
            (self.dirty, self.doc_title())
        } else {
            (self.docs[i].dirty, self.docs[i].title())
        };
        if dirty {
            self.close_ask = Some(CloseAsk { index: i, title });
        } else {
            self.close_doc(i);
        }
    }

    pub(crate) fn doc_title(&self) -> String {
        self.session
            .as_ref()
            .map_or_else(|| self.job.name.clone(), |s| s.project.name.clone())
    }

    pub(crate) fn after_switch(&mut self) {
        self.problems = None;
        self.error = None;
        self.fill = None;
        self.modify = None;
        (self.guiding, self.guide_drag) = (None, None);
        (self.new_cabinet, self.drawing) = (None, None);
        self.start = false;
        self.refresh();
        self.viewport.refit();
        for v in &mut self.views {
            v.refit();
        }
    }

    /// Closing the window with unsaved documents: the close is held back and each one is asked about in turn
    /// (Save / Don't save / Cancel); once none is left the window closes. Cancel keeps the program open.
    pub(crate) fn quit_check(&mut self, ctx: &eframe::egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.screenshot.is_none() {
            if !self.any_dirty() {
                return;
            }
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::CancelClose);
            self.quitting = true;
        }
        if !self.quitting || self.close_ask.is_some() || self.aux_close.is_some() {
            return;
        }
        let next = (0..self.docs.len()).find(|&i| {
            if i == self.active {
                self.dirty
            } else {
                self.docs[i].dirty
            }
        });
        match next {
            Some(i) => {
                self.switch_doc(i);
                self.request_close(i);
                ctx.request_repaint();
            }
            // No part is left: the project, drawing and render documents are asked about in turn.
            None => match [
                crate::AuxKind::Project,
                crate::AuxKind::Drawing,
                crate::AuxKind::Render,
            ]
            .into_iter()
            .find(|&kind| self.aux_dirty(kind))
            {
                Some(kind) => {
                    self.aux_close = Some(kind);
                    ctx.request_repaint();
                }
                None => ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close),
            },
        }
    }

    /// The project, drawing or render document of this kind has unsaved changes.
    pub(crate) fn aux_dirty(&self, kind: crate::AuxKind) -> bool {
        match kind {
            crate::AuxKind::Project => self.project.as_ref().is_some_and(|s| s.dirty),
            crate::AuxKind::Drawing => self.drawing_doc.as_ref().is_some_and(|s| s.dirty),
            crate::AuxKind::Render => self.render_doc.as_ref().is_some_and(|s| s.dirty),
        }
    }

    fn any_dirty(&self) -> bool {
        self.dirty
            || self
                .docs
                .iter()
                .enumerate()
                .any(|(i, d)| i != self.active && d.dirty)
            || [
                crate::AuxKind::Project,
                crate::AuxKind::Drawing,
                crate::AuxKind::Render,
            ]
            .into_iter()
            .any(|kind| self.aux_dirty(kind))
    }

    /// The "Save changes?" window before closing a tab.
    pub(crate) fn close_window(&mut self, ctx: &eframe::egui::Context) {
        let Some(ask) = &self.close_ask else { return };
        let (index, title) = (ask.index, ask.title.clone());
        let mut choice = None;
        eframe::egui::Window::new(crate::i18n::t("Close project"))
            .collapsible(false)
            .resizable(false)
            .anchor(eframe::egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(crate::i18n::t(format!("Save changes to “{title}”?")));
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Save")).clicked() {
                        choice = Some(0);
                    }
                    if ui.button(crate::i18n::t("Don't save")).clicked() {
                        choice = Some(1);
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        choice = Some(2);
                    }
                });
            });
        match choice {
            Some(0) => {
                self.close_ask = None;
                self.switch_doc(index);
                self.save(false);
                if self.dirty {
                    // The save dialog was cancelled or saving failed: stay open.
                    self.quitting = false;
                } else {
                    self.close_doc(self.active);
                }
            }
            Some(1) => {
                self.close_ask = None;
                self.close_doc(index);
            }
            Some(_) => (self.close_ask, self.quitting) = (None, false),
            None => {}
        }
        // The next question, or the close itself, comes on the next frame.
        if self.quitting {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::App;

    /// "New" doesn't overwrite the open project: it stays in its tab with its name and changes.
    #[test]
    fn new_project_keeps_the_open_one() {
        let mut app = App::default();
        app.exec("project.rename", json!({ "name": "Kitchen" }));
        app.exec(
            "material.add",
            json!({ "name": "Chipboard 16", "thickness": 16, "sheet": [2800, 2070], "coef": 1.2 }),
        );
        assert!(app.dirty);
        app.new_project();
        assert_eq!((app.docs.len(), app.active), (2, 1));
        assert_eq!(app.doc_title(), "New project");
        assert!(!app.dirty);
        assert_eq!(app.docs[0].title(), "Kitchen");
        app.switch_doc(0);
        assert_eq!(app.doc_title(), "Kitchen");
        assert!(app.dirty);
        assert_eq!(
            app.session.as_ref().map(|s| s.project.materials.len()),
            Some(1)
        );
        // Close the "Kitchen" tab; the new project remains.
        app.close_doc(0);
        assert_eq!((app.docs.len(), app.active), (1, 0));
        assert_eq!(app.doc_title(), "New project");
    }

    /// Two individual panels in a row don't overlap (previously the second one landed on top of the first).
    #[test]
    fn added_panels_do_not_overlap() {
        let mut app = App::default();
        app.exec(
            "material.add",
            json!({ "name": "Chipboard 16", "thickness": 16, "sheet": [2800, 2070], "coef": 1.2 }),
        );
        app.add_object("panel");
        app.add_object("panel");
        app.add_object("cabinet");
        let parts = app.parts.as_ref().unwrap();
        for (i, a) in parts.iter().enumerate() {
            for b in &parts[i + 1..] {
                if a.owner == b.owner {
                    continue;
                }
                let apart = (0..3).any(|k| {
                    a.origin[k] + a.size[k] <= b.origin[k] + 1e-6
                        || b.origin[k] + b.size[k] <= a.origin[k] + 1e-6
                });
                assert!(apart, "{} and {} overlap", a.panel.name, b.panel.name);
            }
        }
    }

    /// A part hidden with the eye icon stays hidden in its project when switching tabs.
    #[test]
    fn hidden_parts_belong_to_their_project() {
        let mut app = App::default();
        app.exec(
            "material.add",
            json!({ "name": "Chipboard 16", "thickness": 16, "sheet": [2800, 2070], "coef": 1.2 }),
        );
        app.add_object("panel");
        app.add_object("panel");
        let first = crate::Sel::of(app.parts.as_ref().unwrap(), 0);
        app.hidden.insert(first);
        assert_eq!(app.hidden_parts().into_iter().collect::<Vec<_>>(), vec![0]);
        app.new_project();
        assert!(app.hidden_parts().is_empty());
        app.switch_doc(0);
        assert_eq!(app.hidden_parts().into_iter().collect::<Vec<_>>(), vec![0]);
    }

    /// Unsaved changes: ask first instead of closing.
    #[test]
    fn closing_dirty_project_asks() {
        let mut app = App::default();
        app.exec("project.rename", json!({ "name": "Wardrobe" }));
        app.request_close(0);
        assert!(
            app.close_ask
                .as_ref()
                .is_some_and(|a| a.title == "Wardrobe")
        );
        assert_eq!(app.doc_title(), "Wardrobe");
    }

    /// Closing the window: an unsaved project in a background tab is asked about; Cancel keeps the window open.
    #[test]
    fn closing_window_asks_about_unsaved() {
        use eframe::egui;
        let ctx = egui::Context::default();
        let mut app = App::default();
        app.exec("project.rename", json!({ "name": "Table" }));
        app.new_project();
        let mut frame = eframe::Frame::_new_kittest();
        let mut run = |app: &mut App, close: bool| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .events = if close {
                vec![egui::ViewportEvent::Close]
            } else {
                vec![]
            };
            let mut out = ctx.run_ui(input, |ui| {
                eframe::App::logic(app, ui.ctx(), &mut frame);
                eframe::App::ui(app, ui, &mut frame);
            });
            out.textures_delta.clear();
            out.viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.commands.clone())
                .unwrap_or_default()
        };
        let cmds = run(&mut app, true);
        assert!(cmds.contains(&egui::ViewportCommand::CancelClose));
        run(&mut app, false);
        assert!(app.close_ask.as_ref().is_some_and(|a| a.title == "Table"));
        assert_eq!(app.doc_title(), "Table");
        // "Don't save": the tab closes, nothing unsaved is left, so the window closes.
        let index = app.close_ask.as_ref().unwrap().index;
        app.close_ask = None;
        app.close_doc(index);
        let cmds = run(&mut app, false);
        assert!(cmds.contains(&egui::ViewportCommand::Close));
        // Nothing unsaved: closing is not held back.
        let cmds = run(&mut app, true);
        assert!(!cmds.contains(&egui::ViewportCommand::CancelClose));
    }

    /// A brand-new empty project is not an open document: no tab until something is added.
    #[test]
    fn empty_project_is_not_a_document() {
        let mut app = App::default();
        assert!(app.doc_is_blank(0));
        app.exec("project.rename", json!({ "name": "Kitchen" }));
        assert!(!app.doc_is_blank(0));
    }

    /// A part view (3D, Parts, Cutting) comes in front of the Start page and of a project, drawing or render tab.
    #[test]
    fn part_view_leaves_a_document_tab() {
        let mut app = App {
            start: true,
            aux_tab: Some(crate::AuxKind::Render),
            ..App::default()
        };
        app.show_pane(crate::Pane::Parts);
        assert!(!app.start);
        assert_eq!(app.aux_tab, None);
        assert_eq!(app.view, crate::Pane::Parts);
    }

    /// Closing the window asks about an unsaved project document too, before anything is lost.
    #[test]
    fn closing_window_asks_about_an_unsaved_document() {
        use eframe::egui;
        let path = std::env::temp_dir().join(format!(
            "cabinetcraft-doc-quit-{}.cabprj",
            std::process::id()
        ));
        std::fs::write(
            &path,
            cabinetcraft_core::assembly::Assembly::new("Kitchen", "").save(),
        )
        .unwrap();
        let state = crate::project::State::open(&path).unwrap();
        let mut app = App {
            project: Some(state),
            aux_tab: Some(crate::AuxKind::Project),
            ..App::default()
        };
        app.project.as_mut().unwrap().dirty = true;
        let ctx = egui::Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events = vec![egui::ViewportEvent::Close];
        let mut out = ctx.run_ui(input, |ui| {
            eframe::App::logic(&mut app, ui.ctx(), &mut frame);
            eframe::App::ui(&mut app, ui, &mut frame);
        });
        out.textures_delta.clear();
        let cmds = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        assert!(cmds.contains(&egui::ViewportCommand::CancelClose));
        assert_eq!(app.aux_close, Some(crate::AuxKind::Project));
        let _ = std::fs::remove_file(path);
    }

    /// Save on a project tab writes that document, not the part behind it.
    #[test]
    fn save_writes_the_active_document() {
        let path = std::env::temp_dir().join(format!(
            "cabinetcraft-doc-save-{}.cabprj",
            std::process::id()
        ));
        std::fs::write(
            &path,
            cabinetcraft_core::assembly::Assembly::new("Kitchen", "").save(),
        )
        .unwrap();
        let state = crate::project::State::open(&path).unwrap();
        let mut app = App {
            project: Some(state),
            aux_tab: Some(crate::AuxKind::Project),
            ..App::default()
        };
        if let Some(s) = &mut app.project {
            s.doc.name = "Saved kitchen".into();
            s.dirty = true;
        }
        app.save(false);
        assert!(!app.project.as_ref().unwrap().dirty);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Saved kitchen"));
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod window_tests {
    use eframe::egui;

    use crate::App;

    /// Ctrl+1–4 switch the tab: 3D, front, parts, cutting; 1–4 without Ctrl switch the 3D camera.
    #[test]
    fn number_keys_switch_the_view() {
        let ctx = egui::Context::default();
        let mut app = App::default();
        let mut frame = eframe::Frame::_new_kittest();
        let key = |k| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        for (k, pane) in [
            (egui::Key::Num3, crate::Pane::Parts),
            (egui::Key::Num4, crate::Pane::Cut),
            (egui::Key::Num1, crate::Pane::Model),
        ] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events: vec![key(k)],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame));
            out.textures_delta.clear();
            assert_eq!(app.view, pane);
        }
        // Alt+4 is x-ray; a digit with Alt doesn't change the view.
        let alt = egui::Event::Key {
            key: egui::Key::Num4,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events: vec![alt],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame));
        out.textures_delta.clear();
        assert_eq!(app.viewport.mode, crate::viewport::Mode::XRay);
        assert_eq!(app.view, crate::Pane::Model);
        // "3" without Ctrl is the top camera, and from the parts table it jumps straight to 3D.
        app.view = crate::Pane::Parts;
        let three = egui::Event::Key {
            key: egui::Key::Num3,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events: vec![three],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame));
        out.textures_delta.clear();
        assert_eq!(app.view, crate::Pane::Model);
        let mut top = crate::viewport::Viewport::default();
        top.set_view(0.0, 89.9);
        assert_eq!(
            (app.viewport.camera.yaw, app.viewport.camera.pitch),
            (top.camera.yaw, top.camera.pitch)
        );
    }

    /// Whole program window: hovering an icon in the palette must open its tooltip.
    #[test]
    fn tool_icons_show_tooltips_in_the_app() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut app = App::default();
        let mut frame = eframe::Frame::_new_kittest();
        let mut time = 0.0;
        let mut run = |app: &mut App, events: Vec<egui::Event>, time: f64| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                events,
                time: Some(time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            run(&mut app, vec![], time);
        }
        // The "Free panel" icon is the first in the horizontal tool bar: find the point where the mouse gets its description.
        let mut found = None;
        'scan: for y in (50..180).step_by(4) {
            for x in (10..1200).step_by(6) {
                let p = egui::pos2(x as f32, y as f32);
                run(&mut app, vec![egui::Event::PointerMoved(p)], time);
                run(&mut app, vec![], time);
                if crate::icons::take_hover(&ctx).is_some_and(|t| t.starts_with("Free panel")) {
                    found = Some(p);
                    break 'scan;
                }
            }
        }
        let p = found.expect("icon not found");
        run(&mut app, vec![egui::Event::PointerMoved(p)], time);
        for _ in 0..15 {
            time += 0.1;
            run(&mut app, vec![], time);
        }
        let tooltip = ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .any(|l| l.order == egui::Order::Tooltip)
        });
        assert!(tooltip, "tooltip did not open");
    }
}
