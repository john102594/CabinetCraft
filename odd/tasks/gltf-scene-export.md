# Issue #7 — Faithful PBR scene export (OBJ/MTL + glTF/GLB)

Objective: implement GitHub issue #7 on branch `feat/issue-7-gltf-export` (from `main`). Runner: `cargo test --workspace` (+ fmt/check/clippy). Delivery: local commits on the feature branch; push/merge left to the user.

## Specs

Source: https://github.com/john102594/CabinetCraft/issues/7

- S1: "Fix OBJ/MTL export (`crates/dowel/src/obj.rs`)":
  - "write `Kd` from `Material.color`, falling back to the current role/name colour only when `color` is unset;"
  - "export finish (e.g. MTL `Ns`/`Pr` from `gloss`, `d` from `transparency`), or document the mapping if MTL cannot carry it faithfully;"
  - "group objects by project instance (instance id/name in `o`/`g`, or per-instance files) and document the coordinate system and units;"
  - "reference textures reliably (copy/relativise option, or emit a manifest) and document `vt = uv / texture_size`."
- S2: "Add glTF 2.0 / GLB export (preferred interchange):"
  - "scene nodes for instances and parts with the same placement as the project;"
  - "PBR materials: `baseColorFactor` from `Material.color` (sRGB → linear), roughness from `gloss`, alpha/transmission from `transparency`, `baseColorTexture` + UV tiling from `texture_size`, `grain` orientation;"
  - "expose through a core command, CLI, MCP `export kind` and the GUI Export menu; document in `docs/MCP.md`, `docs/RENDERING.md` and help texts; update `docs/BACKLOG.md`."
- S3: "Tests: material colour round-trip in OBJ/MTL (untextured + textured); multi-instance project preserves grouping/node hierarchy; finish values exported; glTF/GLB fixture checks every part and material is present (as `docs/RENDERING.md` already requires)."
- S4 Acceptance:
  - "`Cocina John.cabprj` exports `Blanco 18 mm` as light neutral (`#F2F2F0`) and `Taupe 18 mm` as taupe (`#968A7C`), not viewport role colours."
  - "A textured material exports its texture reference and UV tiling, and the mapping survives moving the export folder."
  - "A multi-instance project round-trips instance identity/placement into the external scene."
  - "glTF/GLB export contains every part and material; documented in MCP/CLI/help docs."
  - "`cargo check --workspace`, `cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` pass."

## Tasks

- T1 (S1/S2): core scene extraction (`scene_export.rs`): nodes by part/instance/room with placement, resolved materials (colour, texture, tile, grain, gloss, transparency), UV/colour helpers; preserve `Assembly` in `Job`.
- T2 (S1): OBJ/MTL export from `Scene`: `Kd` from `Material.color` + fallback role; finish mapping; instance `g`/`o` grouping; relative copied textures under `textures/`; material manifest; docs.
- T3 (S2): glTF 2.0 / GLB exporter (`gltf.rs`): hierarchy nodes, PBR materials + embedded base64/GLB textures, UV tiling, extras; GLB and `.gltf` output; docs.
- T4 (S2): CLI (obj update + gltf/glb), MCP `export` kinds, GUI Export menu (parts and project tab), docs/MCP/RENDERING/help/BACKLOG.
- T5 (S3/S4): tests for colour, texture folder move, finish, multi-instance OBJ/GLB, every part/material; full workspace checks.

## Log

- L1 (2026-12-27): User request: "Hay una nueva issue implementala". Issue #7 is the new open issue; implementing on `feat/issue-7-gltf-export`.
- L2 (2026-12-27): Implemented all tasks.
  - Core: `scene_export.rs` (nodes per instance/room/part, material metadata with colour/texture/tile/grain/gloss/transparency, role fallback, placement helpers); `Job` keeps `assembly`.
  - OBJ/MTL (`obj.rs`): Kd from Material.color (sRGB 0..1) with role fallback; Ns/Pr/d finish mapping; `g instance_<id>_<slug>` and instance-prefixed objects; textures copied to `textures/` with relative `map_Kd`; `<stem>.materials.json` manifest (materials, instances, objects).
  - glTF/GLB (`gltf.rs`): nodes per instance with metre translation + Y rotation quaternion, part child nodes, room node; PBR baseColorFactor linear, roughness from gloss, alpha/transmission, embedded textures, TEXCOORD_0 = uv_mm / texture_size_mm, repeat sampler, extras metadata; GLB binary and self-contained .gltf JSON.
  - Adapters: CLI `obj` + `gltf`/`glb`; MCP `export` kinds `gltf`/`glb` (plus `obj` scene-aware) and `export` allowed on open project documents; GUI Export menu adds glTF/GLB entries and supports project tab via Assembly; docs/MCP/RENDERING/help/BACKLOG updated.
  - Tests: `crates/dowel/tests/scene_export.rs` (colour, texture/move/UV/finish, OBJ multi-instance, GLB hierarchy/PBR/embedded texture/container, glTF data URI); MCP test for project export + tool enum; existing tests pass.
- L3 (2026-12-27): Verification on branch: `cargo fmt --all`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` all green. (Note: another cargo process shares target/ and caused lock waits, adding to wall time.)
