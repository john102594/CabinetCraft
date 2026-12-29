# CabinetCraft

CabinetCraft is an independent fork of [dowelcraft](https://github.com/shoman4eg/dowelcraft), focused on production furniture: sliding doors, kitchen hardware, multi-piece assemblies, professional rendering and an LLM-ready MCP interface.

> **Status:** early fork, based on upstream dowelcraft 0.5.0. Expect API and format churn.

## Why this fork

dowelcraft already contains the expensive part of the domain: parametric cabinets, doors, drawers, shelves, partitions, hardware, fasteners, edge banding, nesting, cut lists, drawings and an MCP server. CabinetCraft reuses that core and adds the features needed for production wardrobes and kitchens.

QuadFurn was evaluated as an alternative. It is a good panel CAD with an optimizer, but it has no cabinet/hardware/assembly/MCP domain, so it would require rebuilding most of this feature set. See `docs/decisions/0001-fork-base.md`.

## Goals

- **Sliding doors:** two-track and multi-track systems, overlap and clearance rules, tracks, rollers, guides, drilling and validation.
- **Kitchen hardware:** catalog of hinges, runners, lift systems, handles and connectors, with drilling rules and BOM.
- **Assemblies:** multiple products in one project file (`.cabprj`), transforms, collisions and consolidated BOM.
- **Professional rendering:** glTF/OBJ export plus a Blender headless sidecar, with a material catalog; native `wgpu` PBR later.
- **LLM/MCP:** high-level, validated tools over the existing command API, with undo and structured errors.

## Workspace

```
crates/dowel        `cabinetcraft-core`: geometry, design, nesting, reports, exports, mesh
crates/script       BAZIS-Script runtime (Boa)
apps/gui            `cabinetcraft`: egui/wgpu desktop app
apps/cli            `cabinetcraft-cli`: command-line app
apps/mcp            `cabinetcraft-mcp`: MCP server (stdio)
apps/console        `cabinetcraft-console`: Windows console helper
apps/render         cabinetcraft-render: Bevy PNG render helper and interactive 3D realista viewer (separate process)
```

The core must stay independent of any UI. CLI, GUI and MCP are adapters over the same commands.

## Requirements

- Rust 1.95 or newer.
- Linux GUI build: `libxkbcommon-dev` and `libwayland-dev` (Debian/Ubuntu).
- Linux: `mold` linker (`apt install mold`). `.cargo/config.toml` uses it for faster links; remove those sections if you prefer the default linker.
- Optional: Blender 4.x or newer for the render sidecar.

## Build and test

```sh
cargo check --workspace
cargo test --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

Release build:

```sh
cargo build --release
```

Run the desktop app:

```sh
cargo run -p cabinetcraft -- path/to/part.cabprt
```

Run a command through the same binary (commands and `mcp` work without a window):

```sh
cargo run -p cabinetcraft -- spec path/to/model.b3d -o parts.csv
cargo run -p cabinetcraft -- mcp
```

Install the built binary (`target/release/cabinetcraft`) or use the packaged releases; see `README.upstream.md` for the upstream command reference.

## Upstream

`origin` is intentionally not set yet. `upstream` points to the original project:

```sh
git remote -v
# upstream  https://github.com/shoman4eg/dowelcraft.git
```

After creating the CabinetCraft GitHub repository:

```sh
git remote add origin git@github.com:<your-user>/CabinetCraft.git
git push -u origin main
```

Sync with upstream:

```sh
git fetch upstream
git switch main
git merge upstream/main
```

Resolve conflicts, run the checks above and keep the CabinetCraft-specific modules on top of the upstream core.

## Documentation

- `docs/ROADMAP.md` — phases and milestones.
- `docs/ARCHITECTURE.md` — workspace map, data flow and planned modules.
- `docs/DOCUMENTS.md` — part (`.cabprt`), project (`.cabprj`), drawing (`.cabdraw`) and render (`.cabredr`) documents; cut, budget and library workspaces.
- `docs/THEMES.md` — built-in themes, colour editor and VS Code theme import.
- `docs/LIBRARIES.md` — board and edge-band libraries (the "Libraries" menu).
- `docs/SLIDING_DOORS.md` — sliding-door geometry, rules and commands.
- `docs/RENDERING.md` — render backends, Blender sidecar and materials.
- `docs/MCP.md` — current and planned MCP tools.
- `docs/AGENTS.md` — the OpenCode furniture-design agent (`disenador-muebles`).
- `docs/BACKLOG.md` — feature backlog with priorities.
- `docs/FORK.md` — upstream sync, branches and release notes.
- `docs/UPDATES.md` — publishing releases and the in-app updater.
- `docs/decisions/` — architecture decision records.
- `README.upstream.md` — original dowelcraft README, kept for reference.

## License and attribution

CabinetCraft is distributed under the MIT license, inherited from dowelcraft. Original copyright and notices are preserved in `LICENSE` and `NOTICE.md`.

`NOTICE.md` also records code borrowed from QuadFurn and other projects. Do not remove those notices.

The texture catalog used in the `muebles` project is not part of this repository. Check redistribution rights before adding third-party catalogue images.
