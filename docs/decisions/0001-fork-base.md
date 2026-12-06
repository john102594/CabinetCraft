# 0001 — Fork dowelcraft as the CabinetCraft base

- **Status:** accepted
- **Date:** 2026-12-02
- **Deciders:** project owner

## Context

CabinetCraft needs a base for a production furniture application with:

- parametric cabinets, doors, drawers, shelves and partitions;
- sliding doors with tracks, rollers and clearances;
- kitchen hardware with drilling and BOM;
- multiple products assembled in one scene;
- professional rendering;
- an LLM-ready MCP interface.

The candidates were dowelcraft, QuadFurn, FreeCAD plus addons, or a clean-room build.

## Decision

Fork **dowelcraft** and keep its `crates/dowel` domain as the core. Build CabinetCraft-specific modules on top of it.

## Why

- dowelcraft already has the domain model: cabinets, fronts, drawers, free panels, hardware, fasteners, edge banding, nesting, cut lists, drawings and BAZIS interop.
- Its workspace separates the core (`crates/dowel`), GUI (`apps/gui`), CLI (`apps/cli`) and MCP (`apps/mcp`), so new adapters and modules can be added without rewriting the core.
- It already exposes a command API and an MCP server; the LLM integration becomes an extension, not a new platform.
- It is MIT licensed and has tests and fixtures.
- The features needed next (sliding doors, kitchen hardware, assemblies, rendering) are additive modules, not architectural blockers.

## Alternatives

### QuadFurn

- Strengths: focused panel CAD, four-view editor, guillotine optimizer, PDF/CSV, MIT, native `.deb` and WASM demo.
- Rejected because: it has no cabinet/door/drawer/hardware domain, no CLI/MCP command surface, and no assembly/BOM layer. Most of the CabinetCraft feature set would have to be built from scratch.
- Keep it as a reference for the viewport and optimizer.

### FreeCAD + AIGenFurniture / Woodworking / Cubinets

- Strengths: mature parametric CAD, OCCT kernel, unlimited geometry, native Linux, large community.
- Rejected as the product base because: it is a general CAD, not a furniture domain; the addons are community/early; there is no native cut-list optimizer; productizing the UX and command surface would be a larger effort.
- Keep it as an interoperability/export target and a reference for advanced geometry.

### Clean-room build

- Rejected because: rebuilding the cabinet domain, nesting, reports, drawings, BAZIS compatibility and MCP surface would delay the first usable release by months.

## Consequences

- CabinetCraft inherits dowelcraft's alpha status and API churn.
- The package names were `dowel` / `dowel-craft` until the rename milestone; they are now `cabinetcraft-core` / `cabinetcraft`.
- The upstream `NOTICE.md` and MIT license must be preserved.
- Blender is an optional external renderer, not an embedded library; GPL review is required before bundling.
- Third-party catalogue textures need a separate redistribution review.
- Generic improvements should be offered upstream; CabinetCraft-specific features stay in this fork.
