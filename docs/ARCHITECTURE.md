# Architecture

## Principles

1. **Core first.** `crates/dowel` owns the domain and must not depend on egui, CLI parsing or MCP transport.
2. **One command surface.** GUI, CLI and MCP call the same core commands. A feature is not “done” when only one adapter can use it.
3. **Deterministic geometry.** Given the same project and inputs, parts, drilling, nesting and reports must be reproducible.
4. **Compatible by default.** Keep `.dcraft` and BAZIS interop working; version any breaking format change.
5. **Small modules.** New domains (sliding doors, hardware, assemblies, rendering) get their own modules and tests.

## Workspace

```
crates/dowel        `cabinetcraft-core`
  src/design/        project model, cabinets, fronts, free panels, commands
  src/design/commands.rs  command dispatch and JSON parameters
  src/design/catalog.rs   global board and edge-band libraries (materials.json, edges.json)
  src/nest.rs        sheet cutting
  src/report.rs      reports and documents
  src/drawing.rs     drawings
  src/pdf.rs         PDF generation
  src/export.rs      BAZIS export
  src/obj.rs         OBJ export
  src/mesh.rs        contour extrusion and triangulation
  src/library.rs     .fr3d hardware models
crates/script        BAZIS-Script runtime (Boa)
apps/gui             egui/wgpu desktop app
apps/cli             command-line adapter
apps/mcp             MCP server (stdio)
apps/console         Windows console helper
```

## Data flow

```
config dir (materials.json, edges.json)
    -> design::catalog -> material.use / edge.use -> project copies
.dcraft / .b3d
    -> Project (materials, edges, cabinets, free panels, blocks, hardware)
    -> design::build -> Vec<Part>
    -> parts / smeta / cut / drawings / export
    -> GUI viewport, CLI output, MCP response
```

Every mutation goes through a command. The GUI’s property editors and the MCP tools should not mutate `Project` directly if a command exists.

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

### Assemblies

Suggested location: `crates/dowel/src/design/assembly.rs`.

- Types: `Assembly`, `ProductInstance`, `Transform`.
- A product instance references a `.dcraft`/product and a position/rotation.
- Aggregated BOM across instances; collision checks between products; shared materials.
- Commands: `assembly.add`, `assembly.place`, `assembly.remove`, `assembly.bom`.
- Rendering: export the whole assembly, not one product at a time.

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

- `.dcraft` is JSON tagged `"format": "dowel-craft/2"`; missing fields fall back to defaults, so older files load unchanged. Version the format for a breaking change.
- BAZIS `.b3d`/`.fr3d` import/export must keep working; add fixtures.
- Do not rename command names or JSON fields without a migration.

## Testing

- Unit tests in the core for every new rule (sliding clearances, drilling, BOM, nesting).
- Golden files for `.dcraft`/`.b3d` round-trips and report output.
- MCP integration tests for each tool.
- GUI smoke tests only where the core cannot cover the behavior.

## Open questions

- Do sliding doors belong to a cabinet template or to a free-standing opening?
- Are assemblies a list of product files or a single project with instances?
- Does the first render backend ship as a Blender sidecar or require a separate Blender install?
- How much of the BAZIS compatibility layer remains a product requirement?
