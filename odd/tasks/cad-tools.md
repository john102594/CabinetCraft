# CAD tools expansion

Objective: implement the agreed tool inventory for furniture, project, drawing, render and library.
Branch: `feat/cad-tools`. Delivery: work-unit commits on the feature branch; push, PR and merge remain user decisions.
Runner: `cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`.

## Specs

S1 Mounting. The eight approved types: `standing`, `anchored`, `french_cleat`, `hanging_rail`, `suspended`, `adjustable_legs`, `built_in`, `island`. Add `mount`, `mount_clearance`, `mount_height`, `anchor`, `rail` and `cleat` to `Cabinet`. `legs: true` behaves as `adjustable_legs`; old `.cabprt` files load as `standing`. `cabinet.add` and `cabinet.set` accept them; `mount.list` lists types and defaults; `mount.validate` reports missing wall or ceiling, invalid clearance, or a missing rail/cleat. Mount hardware enters `design::hardware`, the BOM and the budget. The wizard shows a Mounting control; Properties shows the section; 3D shows the cleat, rail or rods.

S2 Furniture templates: `mueble alto`, `bajo con cajones`, `bajo con puertas`, `fregadero`, `torre de horno`, `isla`, `placard`, `placard corredizo`. They are parameter presets over `cabinet.add`, shown as cards in the wizard.

S3 Handles and door styles. `Gola` exists. Add door styles (`flat`, `gola`, `glass`, `frame`), handle kinds (`none`, `bar`, `knob`, `gola`), position and length, drilling in the hardware library, 3D geometry and render materials.

S4 3D handles and per-front editing. Add a 3D resize gizmo in the part editor and per-front editing (width, height, position, gap) with one undo step per gesture. Keep the door count as the generator and add per-front overrides.

S5 Fills, end panels, continuous plinth and automatic countertop. Fills and end panels are part-level; continuous plinth and countertop are run-level.

S6 Validation: door swing arcs, drawer extension, instance collisions and sliding-leaf weight against rail capacity. Keep the 1 mm collision tolerance unless the user changes it.

S7 Section and exploded views: section plane, per-part explode offsets, viewport slider and render clipping. Save the state in the document.

S8 Project mates and snapping: face/edge selection, coincident/flush/distance/angle mates and snapping during drag. Keep `instance.join` working.

S9 Align and distribute instances by AABB edges and centers with multi-selection.

S10 Instance arrays (rows, columns, step, rotation) and moving an explicit group as one run.

S11 Wall openings: door/window, position along the polyline, width, height and sill. Wall geometry shows the holes in 2D and 3D.

S12 Baseboard per wall and a ceiling object, both real geometry.

S13 Automatic countertop and continuous plinth over a run, with overhang, thickness and L joins; refresh when instances move or are removed.

S14 Collision separation: highlight collisions in 2D/3D and separate an instance along the minimum axis. Reuse `project.collisions`.

S15 Groups, visibility, exploded view and assembly tree. Explicit groups with members, visible flags on instances/walls/floors, explode offsets and a tree. Groups also drive run-level tools, cut lists and render.

S16 Project render from the project tab and a consolidated BOM report.

S17 Drawing real panel contours and holes; hidden-line removal is phase 2.

S18 Drawing section, detail and auxiliary views with clipping and labels.

S19 Dimension kinds: aligned, horizontal, vertical, radial, diametral, angular, chain and baseline. No tolerances in Drawing.

S20 Part balloons and a BOM table on the sheet.

S21 Title-block templates, layers, PDF export and print scale.

S22 Render HDRI/IBL, physical sun, exposure and white balance. HDRI assets are downloaded on demand.

S23 PBR maps (albedo, roughness, metalness, normal) and a visual material library.

S24 Orthographic camera, safe frame and studio/interior presets.

S25 Render-only floor, walls, splashback and appliances.

S26 Render queue, batch, denoise, transparent PNG and render history.

S27 Visual template/part gallery with generated thumbnails.

S28 Favorite and collection columns and filters; files remain the source of truth.

S29 Autosave and version snapshots with restore and retention.

S30 Plugin API deferred. A safe declarative command-bundle API; no arbitrary code over MCP.

### Assumptions

A1 A run is an explicit group of instances.
A2 Ceilings and baseboards are real geometry.
A3 Wall openings are holes; door/window objects are optional later.
A4 Fronts stay count-driven with per-front overrides.
A5 HDRI assets are downloaded on demand, not bundled.
A6 No arbitrary plugin code.
A7 Hidden-line removal is phase 2.
A8 Drawing has no tolerances.
A9 Collision tolerance stays at 1 mm unless the user changes it.

## Tasks

T1 — S1 — Mount core: `MountKind`, Cabinet fields, commands, validation, BOM/hardware, migration and tests. Route: delegated. Status: implemented and verified. Commit: `95c13bb`.
T2 — S15 — Project groups and visibility core: `Group`, `Assembly.groups`, visible flags, group commands and tests. Route: delegated. Status: implemented and verified. Commit: `11cc47a`.
T3 — S22/S24 — Render document fields: projection, exposure, white balance, environment, environment intensity, safe frame, `render.set` validation and GUI controls. Route: delegated. Status: implemented and verified. Commit: `dc9813d`.
T4 — S28 — Library index migration: `thumbnail`, `favorite`, `collection`, `set_*` methods and migration tests. Route: delegated. Status: implemented and verified. Commit: `26ce2b4`.
T5 — S17/S20 — Drawing BOM and real front contours: `front_contours`, SVG contours, BOM rows/table, `drawing.bom` and tests. Route: delegated. Status: implemented and verified. Commit: `132694c`.
T6 — S1 — Mount GUI and 3D: wizard control, Properties section, cleat/rail/rod meshes. Route: delegated. Status: implemented and verified. Commits: `9c5c348`, `eedc45a`.
T7 — S2 — Furniture templates. Route: delegated. Status: implemented and verified. Commit: `9c5c348`.
T8 — S3 — Door styles and handles. Route: delegated. Status: implemented and verified. Commit: `eedc45a`.
T9 — S4 — 3D resize gizmo and per-front editing. Route: delegated. Status: partial: per-front overrides, the properties editor and 3D front selection are in `598caec`; the 3D resize gizmo remains.
T10 — S5 — Fills, end panels, continuous plinth and automatic countertop. Route: pending.
T11 — S6 — Swing, drawer, collision and weight validation. Route: pending.
T12 — S7 — Section and exploded views. Route: pending.
T13 — S8 — Project mates and snapping. Route: pending.
T14 — S9 — Align and distribute. Route: delegated. Status: implemented and verified. Commit: `fbc8f70`.
T15 — S10 — Instance arrays and run movement. Route: delegated. Status: implemented and verified. Commit: `fbc8f70`.
T16 — S11 — Wall openings. Route: delegated. Status: implemented phase 1: door/window holes split the wall into piers, lintel and sill panels; real contour holes remain. Commit: `bed9e03`.
T17 — S12 — Baseboards and ceiling. Route: delegated. Status: implemented and verified. Commit: `a7686d7`.
T18 — S13 — Automatic countertop and plinth over a run. Route: delegated. Status: implemented and verified. Commit: `a7686d7`.
T19 — S14 — Collision separation. Route: delegated. Status: implemented phase 1: `instance.separate` on the minimum floor axis; GUI highlighting remains. Commit: `bed9e03`.
T20 — S15 — Assembly tree, visibility UI and exploded view. Route: pending.
T21 — S16 — Project render and consolidated BOM. Route: pending.
T22 — S18 — Drawing section, detail and auxiliary views. Route: pending.
T23 — S19 — Drawing dimension kinds. Route: delegated. Status: implemented: aligned/horizontal/vertical/radial/diametral in `bc71368`, angular/chain/baseline in `0a55337`.
T24 — S21 — Drawing title block, layers, PDF and print scale. Route: delegated. Status: implemented phase 1: layers, title blocks, print scale and PDF (`0e10245`); mount section views, automatic shelf/partition dimensions, BOM preview, true sheet numbering and `drawing export .pdf` in `e1f0cb1`.
T25 — S22 — Render HDRI, sun, exposure and white balance. Route: delegated. Status: partial: exposure/white balance in `a36b2c6`; LDR equirectangular environment loading and IBL in `5593f5e`; true `.hdr`/`.exr` decoding remains.
T26 — S23 — PBR maps and material library. Route: pending.
T27 — S24 — Orthographic camera, safe frame and presets. Route: delegated. Status: partial: real orthographic rendering and the safe-frame overlay are in `a36b2c6`; the render window now writes a closed and an open pair by default in `f0387d4`; the interactive preview stays parallel.
T28 — S25 — Render scene objects. Route: pending.
T29 — S26 — Render queue, batch, denoise and history. Route: pending.
T30 — S27 — Library gallery and thumbnails. Route: pending.
T31 — S28 — Library favorites and collections UI. Route: delegated. Status: partial: filters and per-entry save are in `1c77aa5`; thumbnails and the visual gallery remain.
T32 — S29 — Version history and autosave. Route: delegated. Status: partial phase 1: autosave, retention, restore and the history dialog are in `ac4c84a`; cloud sync and automatic merge remain out of scope.
T33 — S30 — Plugin API. Route: pending.
T34 — CLI project support: `Job::open` reads `.cabprj` and converts it with `Assembly::to_part_project`, so `cut`, `drawings`, `spec`, `smeta`, `check`, `obj` and `raskroy` run over projects. Commit: `e7fe610`.

## Log

L1 (2026-12-07): "También pondría en las herramientas de mueble el tipo de montaje si es anclado si es de tío enganchado y otros,  en proyecto agregaría mejorar la herramienta de dibujo de piso y paredes que permita crearlo con cotas al estilo croquis de solodwork que después se extruye, en dibujo no meter tolerancias lo demas si, en render, y si lo de la biblioteca también asi tal cual como lo sugieres  construyendo el plan detallado pars cada mejoea"
L2 (2026-12-07): "Esos tipos de montaje están bien que necesitas para implementar cada una de esas herramientas"
L3 (2026-12-07): "Dale arranca con la implementsvion de todo podemos dividirlo en 5 suba gentes orquestadores que cada uno tenga su grupo de subagentes? La idea es que cada subagente orquestador lídere un bloque que te parece o te quedo tu como orquestado de todo y lanzas 10 15 subagentes que trabajen esto en paralelo en diferentes Woktress?"
L4 (2026-12-07): Wave 1 integrated. `cargo test --workspace` green: 134 core, 55 GUI and the remaining adapter suites; `cargo clippy --workspace --all-targets -- -D warnings` clean. Commits: mount `95c13bb`, groups `11cc47a`, render `dc9813d`, library index `26ce2b4`, library UI `1c77aa5`, drawing `132694c`.
L5 (2026-12-07): `cargo fmt --all` reformatted 63 unrelated files with about 19k inserted lines. Reverted every formatting-only file, restored the touched files to HEAD and had each writer re-apply only the semantic changes. Final diff is about 1.5k authored lines.
L6 (2026-12-07): `gentle-ai review mode status` reports receipt-driven development off by global decision; no native review was started. Push and PR remain user decisions.
L7 (2026-12-07): Wave 2 integrated. `cargo test --workspace` green: 144 core, 58 GUI, 27 render helper and the remaining suites; `cargo clippy --workspace --all-targets -- -D warnings` clean. Commits: furniture `9c5c348`, project arrangement `fbc8f70`, dimensions `bc71368`, render tone `a36b2c6`.
L8 (2026-12-07): CLI `RenderOptions` now carries projection, exposure, white balance and safe frame; the CLI render-document path and the GUI render window share the same adapter, and the duplicated GUI helper launch was removed.
L9 (2026-12-07): Wave 2 leaves these partials for later waves: 3D mount meshes, HDRI/environment loading, angular/chain/baseline dimensions, and a perspective interactive preview.
L10 (2026-12-07): Wave 3 integrated. `cargo test --workspace` green: 157 core, 70 GUI, 27 render helper and the remaining suites; `cargo clippy --workspace --all-targets -- -D warnings` clean. Commits: door styles/mount meshes `eedc45a`, room extras `a7686d7`, remaining dimensions `0a55337`, autosave `ac4c84a`.
L11 (2026-12-07): Wave 3 keeps these partials for later waves: glass uses the door material, mount/handle furniture views are boxes until their `.fr3d` models are wired, HDRI/environment loading, perspective interactive preview, and the plugin API.
L12 (2026-12-07): Wave 4 integrated. `cargo test --workspace` green: 172 core, 70 GUI, 30 render helper and the remaining suites; `cargo clippy --workspace --all-targets -- -D warnings` clean. Commits: environment IBL `5593f5e`, per-front overrides `598caec`, wall openings/separation `bed9e03`, drawing layers/title blocks `0e10245`.
L13 (2026-12-07): Wave 4 partials: 3D front resize handles, real wall-opening contours/3D reveals, collision highlighting, and true HDR/EXR environment decoding. The 3D front selection is wired through `main.rs` by the parent.
L14 (2026-12-07): Real kitchen test exposed the CLI/project gap and the drawing gaps. Fixed `Job::open` (`.cabprj`), added mount section views, automatic cabinet dimensions, BOM preview, true sheet numbering, polyline contours and PDF export (`e7fe610`, `e1f0cb1`), and the Closed + open render pair (`f0387d4`). The clean test plan renders module A/B (600 × 750 × 350, no back, French cleat) and the 1200 mm run, with a 16-part final cut, 61.3 % sheet usage and closed/open PNGs.