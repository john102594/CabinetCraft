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

### Assemblies

- `Assembly`/`ProductInstance` with transforms.
- Collision checks and consolidated BOM.
- Add/place/remove commands.

**Exit criterion:** three products placed in one scene, no false collisions, one aggregated cut list.

## Phase 2 — Rendering

- glTF/GLB export with materials and UVs; OBJ fallback.
- Blender headless sidecar with a scene template and material catalog.
- Render presets (studio, wall/floor, transparent background).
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
