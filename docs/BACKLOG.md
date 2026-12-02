# Backlog

Priority: **P0** blocks the first milestone, **P1** next, **P2** later.

## Milestone M1 — CabinetCraft baseline + sliding door MVP

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| CC-001 | Rename workspace packages, binaries, UI title and MCP server to CabinetCraft | P0 | todo | Keep `dowel` core name or rename to `cabinetcraft-core`; decide before publishing |
| CC-002 | Adapt CI, release workflows and packaging to the new names | P0 | todo | Upstream workflows are in `.github/workflows` |
| CC-003 | Add a fixture wardrobe and a golden test for the current output | P0 | todo | Use a small 2-door project |
| SD-001 | Sliding door domain and commands | P0 | todo | `sliding_door.add/set/remove/validate` |
| SD-002 | Two-track layout with overlap and clearances | P0 | todo | 2 leaves, 50 mm overlap, top/bottom clearances |
| SD-003 | Generate leaves, tracks, rollers and guides | P0 | todo | Tracks as parts/linear items; hardware BOM |
| SD-004 | Sliding door validation and tests | P0 | todo | Weight, deflection, clearance, impossible geometry |
| RD-001 | glTF/OBJ export for the render sidecar | P1 | todo | glTF preferred; OBJ fallback |
| RD-002 | Blender headless render command and studio preset | P1 | todo | External Blender; GPL review |
| MCP-001 | High-level MCP tools for cabinet and sliding doors | P1 | todo | See `docs/MCP.md` |
| MCP-002 | MCP integration tests | P1 | todo | One fixture per tool |

## Milestone M2 — Kitchen hardware + assemblies

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| HW-001 | Hardware catalog: hinges, runners, lift systems, handles | P1 | todo | Native catalog plus `.fr3d` |
| HW-002 | Drilling rules and BOM for kitchen hardware | P1 | todo | Hinge cup/plate, runner screws, handle holes |
| AS-001 | Assembly and product instances | P1 | todo | Transforms, ids, BOM roll-up |
| AS-002 | Collision checks and validation | P1 | todo | Product-vs-product and door travel |
| AS-003 | Assembly cut list and render | P1 | todo | One consolidated output |
| SD-005 | Three-track and corner sliding systems | P2 | todo | After the two-track MVP |
| HW-003 | Appliance/filler/countertop rules | P2 | todo | Kitchen runs |

## Milestone M3 — Rendering and productization

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| RD-003 | Material catalog and texture pipeline | P1 | todo | Catalog JSON + PBR parameters; licensing review |
| RD-004 | Native `wgpu` PBR viewport | P2 | todo | IBL, shadows, SSAO, TAA; same render interface |
| RD-005 | Render presets and batch rendering | P1 | todo | Studio, wall/floor, transparent, detail |
| UI-001 | UI polish and onboarding | P2 | todo | Keep egui or evaluate a new shell |
| PKG-001 | Linux packaging (deb/AppImage/Flatpak) | P2 | todo | Windows/macOS later |
| DOC-001 | User guide, examples and video scripts | P1 | ongoing | Every feature gets a short guide |

## Non-goals for now

- Cloud sync, multi-user editing and a hosted service.
- Full CAM postprocessor library.
- Mobile UI.
- Replacing BAZIS import/export.
- Redistributing third-party catalogue textures without permission.

## First iteration plan

1. Run `cargo check --workspace` and fix the GUI system dependencies.
2. Rename the project and binary; keep upstream compatibility.
3. Add `sliding.rs` types and `sliding_door.add` with a two-leaf layout.
4. Add a fixture wardrobe and tests.
5. Export the parts and a Blender render.
6. Wire the MCP tool.
