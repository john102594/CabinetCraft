# OpenCode agents

The shop's design agent lives in `.opencode/agents/disenador-muebles.md`. OpenCode
discovers it from the repository root; select `disenador-muebles` in the agent
picker and describe the piece or the kitchen.

## What it does

1. Reads everything once with the `catalog` tool: board materials, edge
   bandings, hardware, methods, mounts and furniture templates. Command
   parameters are looked up on demand with `help` (`help {command, scope}`).
2. Interviews the user in Spanish with one `question` form: type, size, carcass
   material and priority (laterales corridos `sides` or superior e inferior
   corridos `top-bottom`), fronts, opening (gola / handle / push), drawers,
   interior, mount, countertop, client. It proposes the shop defaults for
   everything the customer does not decide. It asks for missing dimensions,
   door method and priority before building. Photos the user shares are visual
   references (style, layout, proportions) combined with explicit sizes; they
   never replace dimensions, method or priority.
3. Repeats the brief and waits for an explicit confirmation before any write.
4. Builds with the CabinetCraft MCP, runs `check` until it is empty, shows two
   pictures (closed and open) and iterates.
5. Writes the PDF only after the user approves the design.

## Two modes

- **Pieza**: one `.cabprt` built with `project_new`.
- **Cocina / ambiente**: a `.cabprj` built with `project_build` (or `assembly_new`).
  Every module is a separate `.cabprt`: the file tools `template_build` /
  `part_build` build the missing modules by path (in parallel, no open document
  needed) and `project_build` places them all in one call. `instance.sync` is the
  link after a module changes; the kitchen is never one big cabinet.

Outputs go under `out/muebles/<slug>/`: the part files, the project document, the
closed and open PNGs and the PDF. `out/` is ignored by git. The MCP server runs
in the CabinetCraft repository (`cwd` in its OpenCode entry), so these are the
paths the agent hands to the tools.

## Permissions

The agent only has the CabinetCraft MCP tools, the `cabinetcraft` skill and the
question tool. It cannot run shell commands, edit files, use Code Mode, run
scripts, connect to the window or launch subagents. Destructive MCP commands are
blocked by the prompt and need explicit confirmation from the user.

## Photoreal pictures

`render_photo` runs the native `cabinetcraft-render` helper, so the process that
runs the MCP server needs a display. Under OpenCode, give the `cabinetcraft` MCP
entry the session's `WAYLAND_DISPLAY` (or `DISPLAY`) and `XDG_RUNTIME_DIR`; the
repository's docs describe the helper in `docs/RENDERING.md`. If the helper is
unavailable, the agent falls back to the schematic `render_iso` pictures and says
so.

## Resuming a design

Open the part with `project_open` or the kitchen with `assembly_open`, then ask
for the change. The agent keeps using the same files; it does not rebuild them
from scratch.
