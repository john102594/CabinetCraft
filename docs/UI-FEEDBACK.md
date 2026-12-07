# UI feedback

Running log of UI and UX problems found while testing CabinetCraft. Nothing here is planned or implemented yet: each entry gets a priority and a scope during the planning pass, then moves to `BACKLOG.md`.

IDs are stable. New reports are appended as UI-005, UI-006, and so on.

## UI-001 - New Cabinet: pick the material from the list

**Screen:** New document, Cabinet card, Parameters step.
**Where:** `apps/gui/src/new_doc.rs`, the Part branch of `State::body`; `State::create_part`.

**Now:** `Material` is a free-text field pre-filled with "Board 18", and whatever is typed becomes a material through `material.add`.

**Expected:**
- A dropdown with the project and library materials (the same source as `design::catalog` and the body/door pickers in `apps/gui/src/project.rs`).
- Each row shows name and thickness, e.g. `Board 18 - 18 mm`; choosing a material sets both.
- A separate, explicit "New material..." path for one-off boards, not the default.

**Done when:** the normal flow never needs a typed material name, and creation fails if no material is chosen.

## UI-002 - New Cabinet: stop asking for thickness (regression)

**Where:** same Part branch and `State::create_part`.

**Now:** a `DragValue` next to the material name edits `thickness`, which is sent to `material.add`.

**Expected:** thickness comes from the selected material. Only the "New material..." form exposes it, together with the sheet size.

**Regression:** this had been fixed before; the current wizard brought it back. Add a test that the created material keeps the library thickness.

## UI-003 - New Cabinet: choose the door type

**Now:** the wizard asks only for the number of doors (`doors`, 0 to 4). There is no door-type choice.

**Context:** in the core, `Cabinet` has `doors: u32`, `door_material`, `door_gap` and `gola`; sliding doors are a separate `SlidingSystem` built by `sliding_door.add`. `apps/gui/src/structure.rs` already distinguishes sliding.

**Expected:** a "Door type" control with at least None, Hinged and Sliding. Hinged maps to `doors`; Sliding creates a sliding system with the chosen number of leaves. More types only after they are defined.

**Open decision:** keep the type as a `Cabinet` field, or keep sliding outside the cabinet and only link them. Resolve in the core first, then in the GUI, CLI and MCP.

**Done when:** a sliding cabinet produces leaves and tracks instead of hinged fronts, and the same field works through the GUI, CLI and MCP.

## UI-004 - New Cabinet: + and - buttons for doors and drawers

**Now:** `Doors` and `Drawers` are plain `DragValue` fields (0 to 4 and 0 to 6).

**Expected:** a compact stepper: `-`, the number, `+`. One click changes the value by one, the buttons disable at 0 and at the maximum, and typing or scrolling still works.

**Done when:** the buttons match the current limits, never go below 0 or above the maximum, and the labels are translated.

## UI-005 - Documents open in floating windows instead of tabs

**Screen:** New document, Project; also Drawing and Render.
**Where:** `apps/gui/src/main.rs` (`open_project`, `open_drawing`, `open_render`); `projects.rs`/`draw_doc.rs`/`render_doc.rs` (`show` uses `egui::Window`); `apps/gui/src/chrome.rs` `doc_tabs`, which only lists part documents.

**Now:** a part opens in the main window and gets a tab; a project opens in a separate floating window on top of the main one, with its own frame and close button, and never appears in the tab strip. Drawings and renders do the same.

**Expected:** every document opens as a tab in the strip, one active at a time, with the same save and close behavior. The Start tab stays. Applies to all four kinds, not only projects.

**Notes:** `docs::Doc` currently stores a part `Session`; supporting the other kinds means giving the tab a document kind (part, project, drawing, render) and one shared render path.

**Status (2026-12-06):** the working tree already opens project, drawing and render as tabs (`AuxKind`/`aux_tab` in `main.rs` and `chrome.rs`). Verify and close.

## UI-006 - Assembly: drag the pieces to move them

**Screen:** Project window, Instances tab, 3D view.
**Now:** the 3D view is read-only: `project.rs` calls `viewport.show(..., &[], |_| false)` and discards the returned `Click`. A newly added part lands at the computed insert position and can only be moved with the X/Z fields and the "Move" button in Properties. Dragging works only in the Room plan (`plan()`), not in the assembly view.

**Expected:** click a piece to select it, drag it to move it on the floor plane (the two axes visible from the current camera), with the 10 mm snap already used in the plan. The position updates while dragging, the file is marked dirty, and the whole drag is one undo step on release.

**Open decision:** move the instance as a whole or drill into a child object. Start with the instance.

## UI-007 - Cabinet mode: do not offer whole cabinets

**Screen:** Part editor, Insert menu.
**Now:** the menu offers Floor cabinet, Wall cabinet, Corner unit and Countertop, next to Free panel and the five "into an opening" tools (shelf, partition, front panel, door, drawers). `tools.rs::add_object` builds those modules.

**Expected:** in a part, the add-geometry entries are only: Shelf, Partition, Panel, Door, Drawers, Free panel. No floor cabinet, wall cabinet, corner unit or countertop: a cabinet is not added inside a cabinet. Hardware from the library stays as a separate section.

**Notes:** a `.cabprt` is internally a `Project` and can hold several cabinets, so this is a UI restriction for now. Decide separately whether the model should enforce one cabinet per part.

**Done when:** the menu has exactly those six entries and no part-editor command can create a second cabinet.

## UI-008 - Drawing preview: zoom and pan the canvas

**Screen:** Drawing window, sheet preview.
**Where:** `apps/gui/src/draw_doc.rs::preview`.

**Now:** the scale is computed to fit the whole sheet into the available rectangle every frame, and the canvas is created with `Sense::click()`. The wheel does nothing and there is no drag; small details cannot be inspected.

**Expected:** the wheel zooms around the cursor, middle-drag or space+drag pans, and a "Fit" button (or double click) returns to the full sheet. The zoom level is part of the window state, not saved in the file.

**Done when:** a detail can be zoomed and panned without moving the sheet, and Fit restores the initial view.

## UI-009 - Drawing: a real quick-dimension tool

**Screen:** Drawing window, Dimensions panel and preview.
**Where:** `apps/gui/src/draw_doc.rs::dimensions_ui` and the pointer handling in `preview`.

**Now:** dimension mode takes two raw clicks and creates an aligned dimension between the exact clicked coordinates. Nothing snaps, and the preview draws each part as a bounding box only: no key points or edges are shown, and there is no highlight of what is under the cursor. Horizontal and vertical dimensions do not exist as tools.

**Expected:**
- Horizontal and vertical dimension tools next to the current aligned one: pick two points and the dimension projects along the chosen axis, with the offset from the panel or the mouse.
- Snapping to corners, endpoints and midpoints of the projected parts within a few pixels, with a visible snap marker.
- The edge or line under the mouse is highlighted (accent colour, thicker) and the measurement is previewed before the click.
- First click sets the origin, the preview follows the mouse with the live distance, second click places; Esc cancels.

**Notes:** the preview projects part bounding boxes (`view_boxes`/`project`), not real outlines, so snapping to actual edges needs the projected geometry, not only the box. Decide whether the quick tool works on box corners first and on real edges later.

**Done when:** a horizontal dimension between two corners of a view takes two clicks, without pixel hunting, and the edge used is visibly highlighted.

## UI-010 - Render: move the camera by hand

**Screen:** Render tab, Camera panel and preview.
**Where:** `apps/gui/src/render_doc.rs` (`camera_ui`, `preview_ui`); `RenderOptions` in `apps/cli/src/render.rs`.

**Now:** the view is set only with the Yaw, Pitch, Target and Zoom numbers, and the preview is the last rendered PNG, static. There is no orbit, pan or zoom to compose the shot.

**Expected:** an interactive 3D preview of the source in the render tab, with the same orbit, pan and zoom as the part viewport. Moving it updates the document camera (yaw, pitch, target, zoom) and marks the file dirty; "Render PNG" uses exactly that view. The numeric fields stay as a precise fallback.

**Notes:** the PNG is produced by the separate `cabinetcraft-render` process, so the preview and the final image must share the camera. Decide whether the preview is the design viewport or a fast low-resolution helper render.

**Done when:** the mouse orbits, the wheel zooms, panning moves the target, and the PNG matches the on-screen view.

## UI-011 - Render: open doors and drawers

**Screen:** Render tab, preview and PNG.
**Where:** `crates/dowel/src/render_doc.rs`, `apps/cli/src/render.rs` (`RenderOptions`), `apps/render/src/lib.rs` (`mesh::build(&parts, |_| false)`).

**Now:** doors and drawers are always closed. `design::build` produces closed parts, the helper skips every opening, and neither the render document nor the options carry an open state.

**Expected:** controls in the render tab to open doors and drawers (a toggle plus an amount, 0-100%, applied to all of them), shown in the preview and used by the PNG. Kept in `.cabredr` so the picture stays reproducible.

**Notes:** `.cabredr` gains optional fields defaulting to closed, and `RenderOptions` is extended; the viewport already has an opening animation (`viewport::Opening`) to reuse. Per-item opening only if a global control is not enough.

**Done when:** a render with doors at 90° and drawers open matches the preview.

## Adding more

Append new entries with the same fields and the next free ID. Do not renumber. Priorities are set in the planning pass.

New UI strings go into `crates/dowel/lang/es.tsv` and `crates/dowel/lang/ru.tsv`.

## Status (2026-12-06)

- **UI-001…004** — material dropdown with thickness, explicit new-material path, door type
  None/Hinged/Sliding (the same `cabinet.add` field through GUI, CLI and MCP) and compact steppers.
- **UI-005** — project, drawing and render are tabs beside parts; one active document, dirty markers,
  Save/Don't save/Cancel on close, and quit asks about both part and auxiliary documents.
- **UI-006** — click selects an instance in 3D; dragging moves it on the floor plane (X/Z) with the
  10 mm toggle, one undo step, and X/Y/Z also follow the drag.
- **UI-007** — part editor Insert has exactly Free panel, Shelf, Partition, Front panel, Door and
  Drawers; whole cabinets/corner units/countertops are refused once the part has its cabinet.
- **UI-008/009** — drawing preview wheel-zooms around the cursor, pans with middle/Space+drag and
  returns with Fit/double-click; aligned/horizontal/vertical dimensions snap to projected box
  corners, endpoints and midpoints with an edge highlight and live distance.
- **UI-010** — the render tab has an interactive 3D preview with orbit/pan/zoom; its camera is written
  into the `.cabredr` (relative zoom: 1 fits) so the PNG uses the same view.
- **UI-011** — `.cabredr` stores door and drawer opening (0…1); the render tab shows it in the 3D
  preview and the helper applies it to the PNG.

Known refinements: dimension snapping uses projected bounding boxes, not real contour edges yet;
UI-010 pan/zoom in the helper is matched by the relative zoom factor but the preview and helper use
different rasterizers, so anti-aliasing differs.

