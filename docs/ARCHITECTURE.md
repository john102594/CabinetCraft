# Architecture

![Arquitectura: núcleo, adaptadores y MCP](images/architecture.svg)

## Principles

1. **Core first.** `crates/dowel` owns the domain and must not depend on egui, CLI parsing or MCP transport.
2. **One command surface.** GUI, CLI and MCP call the same core commands. A feature is not “done” when only one adapter can use it.
3. **Deterministic geometry.** Given the same project and inputs, parts, drilling, nesting and reports must be reproducible.
4. **Compatible by default.** Save parts as `.cabprt` and projects as `.cabprj`; keep reading `.dcraft` and BAZIS interop working; version any breaking format change.
5. **Small modules.** New domains (sliding doors, hardware, assemblies, rendering) get their own modules and tests.

## Workspace

```
crates/dowel        `cabinetcraft-core`
  src/design/        project model, cabinets, fronts, free panels, commands
  src/design/commands.rs  command dispatch and JSON parameters
  src/design/catalog.rs   global board and edge-band libraries (materials.json, edges.json)
  src/assembly.rs    project document (.cabprj): instances, overrides, room surfaces
  src/cut.rs         cut workspace: consolidated list, runs and history
  src/budget.rs      estimate workspace: boards, edges, hardware, prices
  src/partlib.rs     part library index (SQLite, rebuildable)
  src/nest.rs        sheet cutting: parts, sheets, layouts and the engine choice
  src/nest_opt.rs    nesting with the vendored guillotine optimizer
  src/report.rs      reports and documents
  src/drawing.rs     drawings
  src/drawing_doc.rs drawing document (.cabdraw): sheets, views, dimensions, SVG
  src/render_doc.rs  render document (.cabredr): camera, lights, materials, output
  src/pdf.rs         PDF generation
  src/export.rs      BAZIS export
  src/obj.rs         OBJ export
  src/mesh.rs        contour extrusion and triangulation
  src/library.rs     .fr3d hardware models
crates/script        BAZIS-Script runtime (Boa)
vendor/cutopt/guillotine  vendored cutting optimizer (Rust port of PackingSolver)
vendor/packingsolver  reference instances its own test suite reads
apps/gui             egui/wgpu desktop app
apps/cli             command-line adapter
apps/mcp             MCP server (stdio)
crates/assistant     `cabinetcraft-assistant`: AI connectors, streaming chat and per-document conversations (`docs/AI.md`)
apps/console         Windows console helper
```

## Desktop layout

The part editor keeps the parametric controls together. The left column is a vertical split at 50 %
between **Model structure** (the assembly tree) and **Properties**; when nothing is selected the
Properties pane edits the project itself (name, materials, edge bandings, prices and the rest of the
former Project pane). The center holds the 3D, parts and cutting views, and the AI chat is the
right-side panel. The editing tools live in a horizontal icon bar under the document tabs. When a
tool with options is active, its configuration panel takes the left column, hiding Model structure
and Properties; inserting a piece or applying closes the tool and restores the panes, and its icon
starts it again. The dedicated Guide lines pane was removed;
the guide-line tool is still reachable with its `G` shortcut and the core `guide.*` commands.
The Properties pane starts with a header (identity, tree path, `Inherited`/`Modified`/`Read-only` chips and a
reset action for overrides); read-only part data lives in a collapsed `Details` section and the
editable parameters are grouped in collapsible sections with the current values in their titles
(`Part`, `Cabinet`/`Corner unit`/`Countertop`/`Panel`, `Edge facing`, `Contour`, `Priority and oversize`).

In a project document (`.cabprj`) the Instances tab keeps the same narrow left column: the upper part
holds Add model and `In the project`, and a resizable bottom part holds the selected instance's
Properties, leaving the center to the 3D view and the right side to the AI chat. Project name, client
and notes are edited from the `Project parameters` dialog instead of an always-visible header. The
render document (`.cabredr`) puts its settings in a narrow left sidebar with the interactive 3D
preview in the center. The drawing document workspace (`.cabdraw`) is hidden from the GUI for now
(its core format, CLI, MCP and part/project drawing exports remain).

## Cutting engine

`nest.rs` holds the part, sheet and layout types and a greedy guillotine heuristic. `nest_opt.rs`
nests the same parts with the vendored `guillotine` optimizer, a Rust port of the PackingSolver
rectangleguillotine module that lives in `vendor/cutopt/guillotine` and is synced from the
CutOptimazing repository — everything under `vendor/` is copied, not edited.

Sheet size, kerf and trim come from the material library when it has the material by name, so
editing the library updates every document that uses it; otherwise the document's own copy is used,
which is what keeps an old file cutting the same on another machine. An explicit request (the CLI
`--sheet`, `--kerf` and `--trim`) wins over both.

The optimizer is the default engine; the greedy heuristic stays selectable (`Engine::Greedy`) for a
quick look. It is set up like the manual runs of the engine: pack on the fewest sheets valuing the
offcuts by depth with the shop's reusable-leftover rules (a 70 × 1000 strip and a 250 × 250 panel),
three stages, non-exact cuts and a vertical first stage. `nest_with` keeps the optimizer's layout and
falls back to the greedy one only when the optimizer cannot place every part, so no part is lost.
Parts that do not fit the trimmed sheet are reported in `Layout::too_big` before the instance is
built, because the engine rejects an unplaceable part as a whole. The engine's anytime mode keeps
working until the wall clock runs out, so the deterministic mode is used with a fixed tree-search
queue: it stops when the work is done, and the ten-second cap is only a safety valve for
pathological instances. A run records the engine it asked for and every board records the engine
that produced its layout. The cut tree of the solution is kept as `Sheet::cuts`: each guillotine
cut with its position and 1-based place in the cutting order, drawn as a numbered dashed line on
the cutting maps (PDF, HTML and both windows).

## Part library index

`partlib` is a rebuildable SQLite index over the part and project files. Favorites, collections and
thumbnail references are index-only annotations: they are not written to the documents and `reindex`
keeps them by canonical path. Deleting the database loses nothing else; the files remain the source
of truth.

## Data flow

```
config dir (materials.json, edges.json)
    -> design::catalog -> material.use / edge.use -> project copies
.cabprt / .dcraft          part document -> Project
.cabprj                    project document -> Assembly (instances, walls, floors, groups, cut, prices)
    -> design::build -> Vec<Part>          per instance, overrides applied, transformed
    -> cut::consolidated -> nest_opt::nest_with   cut workspace (optimizer or greedy)
    -> budget::build                       budget workspace
    -> parts / smeta / drawings / export
    -> GUI viewport, CLI output, MCP response
.cabdraw                   drawing document -> drawing_doc::Drawing -> SVG/HTML per sheet
.cabredr                   render document -> render_doc::RenderDoc -> backend settings
```

Every mutation goes through a command. The GUI’s property editors and the MCP tools should not mutate `Project` directly if a command exists.

## Documents and assemblies

Core: `crates/dowel/src/assembly.rs`; the part model stays in `src/design/`. The core, the desktop
project window and the MCP tools are implemented; the CLI is not.

- **Chosen model:** a project is its own document (`.cabprj`), not a folder of product files and not a
  list stored inside a part.
- A project holds `Instance`s. Each one embeds a parametric snapshot of the part and a source record
  (path, uid, content hash).
- Per-instance overrides (overall width/height/depth and body/door/back/edge materials) apply to the
  snapshot only; the part file is never edited.
- Transforms: position `[x, y, z]` and rotation around Y.
- Groups are explicit instance lists (runs); instances, walls and floors carry a saved `visible`
  flag. Visibility is display state, not deletion.
- Frozen by default: the snapshot changes only through `instance.sync`/`sync_all`; `instance.status`
  reports `current`, `changed`, `missing`, `invalid` or `snapshot`.
- Room surfaces: walls are polyline chains in plan with one panel per segment; floors are closed
  polygons extruded down.
- Consolidated parts, cut list and estimate run over every instance in project coordinates; collisions
  are axis-aligned box checks with a tolerance.
- Commands: `project.metadata`, `instance.*`, `wall.*`, `floor.*`, `group.*`, `*.visible`,
  `project.validate`, `project.info`, plus `cut.*` and `budget.*`, which also exist on a part.
- See `docs/DOCUMENTS.md` for the document model and the adapter status.

## Drawing and render documents

Core: `crates/dowel/src/drawing_doc.rs` and `crates/dowel/src/render_doc.rs`; the field model and
command lists are in `docs/DOCUMENTS.md`.

- A drawing document (`.cabdraw`) points at a part or a project and keeps sheets, views, dimensions,
  notes and the title block. `svg(sheet)` and `html()` regenerate the sheets from the built parts; no
  bitmap is stored.
- A render document (`.cabredr`) keeps the camera, lights, material overrides and output settings.
  `settings()` is the contract with a render backend, which produces the raster.
- Both formats are tagged and refuse a foreign tag on load. Tests live in the modules and in
  `crates/dowel/tests/drawing_render.rs`.
- The CLI (`drawing`, `renderdoc`) and MCP (`drawing_*`, `renderdoc_*`) are wired; the GUI has no
  editor for either document yet.

## Planned modules

### Sliding doors

Suggested location: `crates/dowel/src/design/sliding.rs`.

- Types: `SlidingSystem`, `SlidingDoor`, `Track`, `Roller`, `Guide`.
- Parameters: opening width/height, leaf thickness, overlap, number of tracks, top/bottom clearances, track profile, roller model.
- Rules: leaf width formula, height formula, overlap, anti-jump clearance, floor guide position, maximum leaf weight.
- Output: leaves as `Part`s, track profiles as parts or linear items, drilling for rollers/guides, validation issues.
- Commands: `sliding_door.add`, `sliding_door.set`, `sliding_door.remove`, `sliding_door.validate`.
- Tests: two-leaf and three-leaf layouts, overlap, clearance, too-tall/too-heavy warnings.

### Kitchen hardware

Suggested location: `crates/dowel/src/design/hardware.rs` plus `library.rs`.

- Catalog entries: hinges, runners, lift systems, handles, connectors, shelf supports.
- Drilling rules: hinge cup/plate, runner screws, lift mounting, handle holes.
- BOM: hardware quantities, prices, supplier/article.
- Commands: `hardware.add`, `hardware.remove`, `hardware.set`, `hardware.catalog`.
- Keep `.fr3d` compatibility; add a native catalog for common kitchen hardware.

### Rendering

Suggested location: `crates/dowel/src/render/` for export, `apps/gui` for the viewport.

- Phase 1: glTF/GLB export with materials and UVs; Blender headless sidecar with a scene template.
- Phase 2: native `wgpu` PBR viewport (IBL, shadows, SSAO, TAA).
- Material catalog: map project materials to texture files and PBR parameters.
- Keep a `RenderRequest`/`RenderResult` interface so the backend can be Blender or native.
- Blender is GPL and must remain an optional external process unless the product is GPL-compatible.

### MCP

Suggested location: `apps/mcp`.

- Keep the existing stdio server as the first implementation.
- Add high-level tools that match domain commands; see `docs/MCP.md`.
- A TypeScript or Python facade is acceptable later if it calls the same command API.

## Compatibility

- Part documents are `.cabprt`; `.dcraft` is read with the same JSON tag, `"format": "dowel-craft/2"`. Missing fields fall back to defaults, so older files load unchanged. Version the format for a breaking change.
- Part identity is additive: `Shelf.id`, `Cabinet.partition_ids`, `Cabinet.drawer_ids` and `Corner.shelf_ids` are optional on read, and `Part.key` is computed at build and never stored. Older files load and gain ids; see `docs/DOCUMENTS.md`.
- Project documents are `.cabprj`, tagged `"cabinetcraft-project/1"`; their embedded snapshots carry the part format unchanged.
- BAZIS `.b3d`/`.fr3d` import/export must keep working; add fixtures.
- Do not rename command names or JSON fields without a migration.

## Testing

- Unit tests in the core for every new rule (sliding clearances, drilling, BOM, nesting).
- Golden files for `.cabprt`/`.dcraft`/`.b3d` round-trips, project documents and report output.
- MCP integration tests for each tool.
- GUI smoke tests only where the core cannot cover the behavior.

## Open questions

- Do sliding doors belong to a cabinet template or to a free-standing opening?
- Does the first render backend ship as a Blender sidecar or require a separate Blender install?
- How much of the BAZIS compatibility layer remains a product requirement?
