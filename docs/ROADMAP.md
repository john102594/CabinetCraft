# Roadmap

## Phase 0 — Fork baseline (current)

- [x] Clone dowelcraft as `CabinetCraft`.
- [x] Keep `upstream` remote; no `origin` until the GitHub repo exists.
- [x] Add project README, AGENTS.md, architecture, MCP and backlog docs.
- [x] `cargo check -p cabinetcraft-core -p cabinetcraft-mcp` passes.
- [x] Rename packages, binaries, UI title and MCP server name to CabinetCraft.
- [x] Adapt CI/release workflows to the new names.
- [ ] Add a first `.dcraft` fixture for regression tests.

**Exit criterion:** `cargo check --workspace` and `cargo test --workspace` pass under the CabinetCraft names.

## Phase 1 — Production domain

### Sliding doors

- Domain types: `SlidingSystem`, `SlidingDoor`, `Track`, `Roller`, `Guide`.
- Two-track and three-track layouts, overlap, top/bottom clearances, anti-jump.
- Leaf width/height formulas; maximum weight warning.
- Track profiles, rollers/guides as hardware; drilling.
- Commands: add/set/remove/validate.
- Tests for 2-leaf and 3-leaf wardrobes.

**Exit criterion:** a 1800 × 600 × 2400 wardrobe with two sliding leaves produces valid parts, hardware, cut list and a render.

### Kitchen hardware

- Catalog: hinges, runners, lift systems, handles, connectors, shelf supports.
- Drilling rules and BOM quantities/prices.
- `.fr3d` compatibility retained.

**Exit criterion:** a base cabinet with hinges, runners and handles produces the expected drilling and BOM.

### Assemblies and project documents

Chosen model: a project is a separate `.cabprj` document with an embedded parametric snapshot per
instance, per-instance overrides and no edits to the source part. See `docs/DOCUMENTS.md`.

- [x] `.cabprt` part extension; `.dcraft` is still read as a part.
- [x] `.cabprj` project: name, client, notes, instances and room.
- [x] Instance transforms (position, rotation around Y) and overrides for overall width/height/depth
      and body/door/back/edge materials.
- [x] Source tracking by path, uid and content hash; `current`/`changed`/`missing`/`invalid`/`snapshot`
      states; `instance.sync` keeps overrides.
- [x] Walls as polyline chains in plan (one panel per segment) and floors as closed polygons extruded
      down.
- [x] Consolidated cut list with saved, selectable optimisation runs.
- [x] Estimate over every instance with price overrides.
- [x] Axis-aligned overlap check.
- [x] GUI project pane: instances, room tools, source badges and overrides.
- [x] New-document wizard: cabinet, project, drawing and render cards, then parameters in the same modal.
- [x] Runtime themes: built-in dark/light, colour editor, viewport/grid tokens and VS Code JSON/JSONC/VSIX import.
- [x] MCP `assembly_*`, `cut_*` and `budget` tools.
- [x] CLI project commands.
- [ ] Clearance and door-travel checks beyond axis-aligned boxes.

**Exit criterion:** three products placed in one scene, no false collisions, one aggregated cut list.

### Part library

- [x] SQLite index in the config directory, rebuilt from `.cabprt`/`.cabprj` files.
- [x] Metadata inside the part (uid, categories, tags, description) and search facets.
- [x] Roots and reindex in the core.
- [x] Library tab in the project window and MCP reindex/search/tag tools.
- [x] CLI library commands.

**Exit criterion:** find a part by category and tag and place it into a project.

### Cut and budget workspaces

- [x] Consolidated cut list from the built parts; runs store parameters, groups and layout; the selected
      run is the one to export.
- [x] Budget rows for boards (m²), edge banding (m) and hardware (pcs), with price overrides.
- [x] Cut and budget tabs in the project window; MCP `cut_*` and `budget` tools.
- [x] CLI cut and budget commands.
- [x] Nesting engine per run: the vendored guillotine optimizer by default, the greedy heuristic on
      request; every board of a run records the engine that produced its layout.

**Exit criterion:** the selected run exports its layout and the estimate matches the project materials.

### Drawing and render documents

- [x] `.cabdraw` core: sheets, front/top/side/isometric views, dimensions, notes and a generated
      title block; one SVG per sheet and a printable HTML page.
- [x] `.cabredr` core: camera, lights, material overrides, output size and preset, with validation and
      compact settings for a backend.
- [x] Sources resolve from `.cabprt` and `.cabprj`; a view can keep one project instance.
- [x] Round-trip, foreign-tag and source-parts tests in `crates/dowel/tests/drawing_render.rs`.
- [x] CLI `drawing`/`renderdoc` commands and MCP `drawing_*`/`renderdoc_*` tools.
- [x] GUI drawing workspace and render pane (project 3D preview and join buttons live in the project window).
- [ ] Automated tests for the three document windows.
- [x] Render a whole `.cabprj` through the backend (converted to a temporary free-panel part project).

**Exit criterion:** a part or a project produces a dimensioned `.cabdraw` sheet and a `.cabredr` render
from the CLI and GUI (MCP exposes the documents and settings; the raster is produced by the helper).

## Phase 2 — Rendering

- [x] PNG render of a part or a whole project with the external helper and `.cabredr` camera/size.
- glTF/GLB export with materials and UVs; OBJ fallback.
- Blender headless sidecar with a scene template and material catalog.
- Render presets (studio, wall/floor, transparent background).
- A render backend that consumes `.cabredr` settings, so camera, lights and materials are reproducible.
- Optional native `wgpu` PBR viewport (IBL, shadows, SSAO, TAA) behind the same interface.

**Exit criterion:** one command renders a product or assembly with catalog materials and returns PNG/EXR.

## Phase 3 — MCP / LLM

- High-level MCP tools with JSON schemas.
- Validation, structured errors, undo and project state.
- Confirmation for destructive operations.
- Integration tests for every tool.

**Exit criterion:** an LLM can create a wardrobe with sliding doors, add hardware, assemble it and request a cut list and render using only MCP tools.

## Phase 4 — Productization

- UI polish and onboarding.
- Packaging (deb/AppImage/Flatpak, Windows/macOS later).
- Documentation, examples and sample projects.
- Performance and large-project tests.

## Non-goals for the first milestones

- Cloud sync and multi-user editing.
- Full CAM postprocessor library.
- Mobile UI.
- Replacing the BAZIS compatibility layer.
