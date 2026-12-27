# Issue #8 — Bloodshot render sidecar (still + video)

Objective: implement GitHub issue #8 on branch `feat/issue-8-blood-sidecar` (from `main`). Runner: `cargo test --workspace` (+ fmt/check/clippy). Delivery: local commits on the feature branch; merge/push left to the user.

## Specs

Source: https://github.com/john102594/CabinetCraft/issues/8

- S1 Core render backend / sidecar runner (`crates/dowel/src/blood.rs`), no `unsafe`, testable without Bloodshot:
  - export document with #7 scene exporter (GLB preferred, textures embedded) into per-job scratch; invoke external Bloodshot worker; parse JSON summary; copy result PNG/MP4 to output; clean scratch.
  - config: `render.blood.command` in `settings.json` + env override `CABINETCRAFT_BLOODSHOT`; clear structured error when missing or worker exits non-zero (include stderr); never bundle/download Bloodshot.
  - worker contract:
    ```
    <worker> still --scene <file.glb> --out <file.png> --width W --height H --view three_quarter|front [--open] [--samples N]
    <worker> video --scene <file.glb> --out <file.mp4> --width W --height H --duration S --fps N --view ... [--move orbit|turntable|crane|static] [--open] [--samples N]
    ```
- S2 MCP tools:
  - `render_blood { source?, path, width?, height?, view?, open?, samples? }` → PNG still, same response as `render_photo` (inline image or `return: "path"`).
  - `render_blood_video { source?, path, width?, height?, duration?, fps?, view?, move?, open?, samples? }` → MP4; returns path + metadata (renderer, dimensions, duration_ms).
  - Both work on saved `.cabprt`/`.cabprj` via `source` and open document; schemas in `apps/mcp/src/lib.rs`; docs in `docs/MCP.md`; integration tests against stub worker.
- S3 CLI + GUI:
  - CLI `cabinetcraft blood <model> -o out.png|out.mp4 [--video] [--width/--height/--duration/--fps/--view/--move/--samples]` documented in `USAGE` + help EN/ES/RU.
  - GUI "Render with Blood (PNG)" + "Animar con Blood…" in File → Export (and/or Render pane) with dialog (output path, resolution, duration, fps, camera move, quality); runs in background, progress/cancel, reports output path, explains how to configure Bloodshot when missing.
  - Reuse the render document (`.cabredr`) camera, size and preset when present.
- S4 Out of scope: Bloodshot worker implementation, GPU toolchain setup, video audio, bundling binaries.
- S5 Acceptance:
  - configured worker: `render_blood` writes PNG of `Cocina John.cabprj` and `render_blood_video` writes MP4.
  - without config MCP/CLI/GUI clear error naming setting/env variable; no crash, no fallback to three-d.
  - tests use stub worker and verify: GLB fed, still/video args, output copy, error propagation, JSON summary parsing.
  - `cargo check --workspace`, `cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` pass.
  - `docs/MCP.md`, `docs/RENDERING.md`, `docs/BACKLOG.md` and CLI/GUI help updated; no GUI/MCP logic in core crate.

## Tasks

- T1 (S1): core `blood.rs` — request/options, command resolution (env + settings.json), scene GLB export to scratch, worker process (args/contract), JSON summary parsing, output copy, scratch cleanup, cancellation, errors; unit tests with stub worker + config resolution.
- T2 (S2): MCP `render_blood`/`render_blood_video` tools, schemas, fast path/source + open doc, shared project support, tests.
- T3 (S3): CLI `blood` command + USAGE/help docs; GUI Blood dialog + background/cancel/poll + File→Export entries + render doc reuse; tests for mapping.
- T4 (S5): docs/MCP/RENDERING/BACKLOG/help updates; stub-worker integration tests; full workspace checks.

## Log

- L1 (2026-12-27): User request: "Hay una nueva issue vamos a trabajrla". Implemented on `feat/issue-8-blood-sidecar` from `main`.
- L2 (2026-12-27): Implemented T1–T4.
  - T1: `crates/dowel/src/blood.rs` — demo core `RenderRequest`/`RenderResult`, `BloodView`/`BloodMove`/`VideoOptions`, `RenderDefaults` (reuses `.cabredr` source/size/camera view/open state), config resolution (`CABINETCRAFT_BLOODSHOT` override + `render.blood.command` nested/flat/array in settings.json), GLB export to scratch via `scene_export`+`gltf`, worker args contract, JSON summary parsing (last JSON object line), output copy, scratch cleanup, stderr error propagation, cancellation flag killing worker; tests with shell stub worker.
  - T2: MCP tools `render_blood` (inline image/return path) and `render_blood_video` (JSON metadata) in `apps/mcp/src/lib.rs` + `fast.rs`; source path and open document (part/project shared tools); strict error naming env/setting when missing.
  - T3: CLI `cabinetcraft blood <model> -o out.png|out.mp4 [--video] [--width --height --view --open --samples --duration --fps --move]` documented in USAGE; `.cabredr` accepted; GUI `blood_ui.rs` dialog via File→Export "Render with Blood (PNG)…" / "Animar con Blood…", background thread, spinner/progress, cancel, output metadata, config hint; render document reuse; Render settings window edits `render.blood.command`; settings `blood` field under `render`.
  - T4: docs/MCP.md, docs/RENDERING.md, docs/BACKLOG.md (RD-006), help EN/ES/RU updated.
- L3 (2026-12-27): Verification: `cargo fmt --all`; `cargo check --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (unit + integration incl. core stub tests, CLI `blood` integration, MCP stub test, GUI dialog tests) green; doc test comment fixed and `cargo test --workspace --doc` green.
