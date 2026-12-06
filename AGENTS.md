# CabinetCraft — agent instructions

Read `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/MCP.md` and `docs/BACKLOG.md` before changing code.

## Build and checks

```sh
cargo check --workspace
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

Linux GUI builds need `libxkbcommon-dev` and `libwayland-dev`. The desktop app is `cargo run -p cabinetcraft -- <project.dcraft>`.

## Architecture rules

- `crates/dowel` (`cabinetcraft-core`) is the domain core and must stay independent of the GUI, CLI and MCP.
- GUI, CLI and MCP are thin adapters over the same commands. Add a core command first, then expose it.
- Keep the `.dcraft` format compatible unless the change is explicitly versioned and documented.
- The workspace forbids `unsafe` code.
- Prefer small, testable modules over adding logic to the GUI.
- Sliding doors, hardware, assemblies and rendering belong in dedicated core modules, not in `apps/gui`.

## MCP rules

- The existing MCP server lives in `apps/mcp`; extend it or build a thin facade over the command API.
- Expose high-level tools with JSON schemas and validation; do not let an LLM execute arbitrary code.
- Destructive operations need confirmation. Return structured errors.
- Update `docs/MCP.md` and add tests whenever a tool changes.

## Rendering rules

- Blender is an optional headless sidecar, not a library. Do not embed Blender binaries without a GPL review.
- Prefer glTF/GLB for materials and interchange; OBJ is acceptable for the first prototype.
- Keep a native `wgpu` renderer as a later option, behind the same render interface.

## Git and attribution

- Use conventional commits. Never add AI attribution or `Co-Authored-By` lines.
- Preserve `LICENSE`, `NOTICE.md` and upstream attribution. `NOTICE.md` includes code borrowed from QuadFurn and other projects.
- Do not remove upstream copyright notices.
- Do not commit user projects, private textures, secrets or generated build output.

## Definition of done

- The change builds and the relevant tests pass.
- User-facing commands and MCP tools are documented.
- Upstream-compatible behavior is preserved or the breaking change is documented.
- No unrelated refactors in the same change.
