# MCP interface

CabinetCraft inherits dowelcraft's stdio MCP server from `apps/mcp`. The server is a JSON-RPC peer that keeps an open project and exposes read/write tools. It is a thin adapter over the same command API used by the GUI and CLI.

## Existing tools

| Tool | Purpose |
|---|---|
| `project_new` | Create an empty project. |
| `project_open` | Open a `.dcraft` project or a BAZIS model. |
| `project_import` | Import a BAZIS model as an editable project. |
| `project_save` | Save the project. |
| `command` | Run any design command with JSON parameters. |
| `parts` | Parts list with material, cut size and thickness. |
| `smeta` | Material and hardware estimate. |
| `cut` | Nest parts on sheets; returns sheets and waste. |
| `export` | Write `cards_html`, `raskroy_xml`, `spec_csv`, `smeta_csv`, `b3d`, `drawings_html` or `obj`. |
| `render_front` | Front PNG (bounding-box preview). |
| `render_iso` | Isometric PNG (bounding-box preview). |
| `run_script` | Run a BAZIS-Script on the project. |
| `window_connect` / `window_disconnect` | Work on the project open in the GUI. |

The `command` tool is the escape hatch: it accepts the same command names as `dowel-craft design` (`cabinet.add`, `drawers.add`, `panel.add`, `panel.set`, `object.move`, etc.).

## Planned high-level tools

The goal is to make the LLM-facing surface intentional instead of exposing only a generic command bus.

| Tool | Input | Output |
|---|---|---|
| `cabinet_create` | width, height, depth, material, plinth, back, doors, drawers, shelves, position | cabinet id + summary |
| `cabinet_update` | id + changed fields | summary |
| `sliding_door_add` | opening, leaf thickness, tracks, overlap, clearance, hardware | leaves, tracks, rollers, warnings |
| `sliding_door_validate` | system id | issues with codes and fixes |
| `hardware_add` | cabinet/opening, hardware id, positions | drilling + BOM rows |
| `assembly_create` | name | assembly id |
| `assembly_place` | assembly id, product path/id, transform | instance id |
| `assembly_bom` | assembly id | consolidated BOM |
| `cut_list` | project/assembly id, sheet, kerf, trim | layout + CSV/PDF |
| `render` | project/assembly id, preset, camera, resolution | PNG path |
| `validate` | project id | model, hardware and clearance issues |
| `undo` / `redo` | — | state summary |

Keep the generic `command` tool for advanced use, but document the high-level tools as the supported LLM path.

## Principles

- **Units:** millimetres.
- **Coordinates:** X right, Y up, Z toward the front (same as the core).
- **Structured output:** return `structuredContent` whenever possible; keep the text summary for humans.
- **Validation:** reject impossible geometry before mutating. Return `isError: true` with a machine-readable code and a human explanation.
- **Undo:** every mutation must be undoable through the core's undo stack.
- **Confirmation:** destructive calls (`*_remove`, `project_new` over an open project) require an explicit flag.
- **No arbitrary code:** do not let the LLM execute shell commands or free-form Rust. `run_script` stays an advanced, explicitly scoped tool.
- **State:** one open project per server process; `window_connect` is an optional live mode.

## Implementation

Start by extending the existing server in `apps/mcp`:

1. Add a core command or a small domain function.
2. Add a typed tool schema in `apps/mcp`.
3. Return structured content and a text summary.
4. Add an integration test with a fixture project.
5. Update this document.

A separate TypeScript/Python MCP facade is acceptable later if it calls the same CLI/JSON-RPC command surface. Do not fork the domain logic into the facade.

## Example: sliding doors

```json
{
  "name": "sliding_door_add",
  "arguments": {
    "cabinet": 1,
    "leaf_thickness": 18,
    "tracks": 2,
    "overlap": 50,
    "top_clearance": 40,
    "bottom_clearance": 20,
    "hardware": "sliding-kit-80"
  }
}
```

The response should include leaf sizes, track lengths, roller/guide quantities, warnings (weight, deflection, clearance) and the ids of the generated parts.

## Transport and security

- stdio for desktop clients; Streamable HTTP later, behind auth.
- Local-only by default. If exposed over a network, add authentication and a project sandbox.
- Never expose arbitrary filesystem paths to the LLM beyond the open project and the configured export directory.
