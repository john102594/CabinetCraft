# MCP interface

CabinetCraft inherits dowelcraft's stdio MCP server from `apps/mcp`. The server is a JSON-RPC peer that keeps an open project and exposes read/write tools. It is a thin adapter over the same command API used by the GUI and CLI.

## Existing tools

| Tool | Purpose |
|---|---|
| `catalog` | Every library in one read-only call, with no open document needed: board materials, edge bandings, hardware catalogue, manufacturing methods, mount types and furniture templates as `{materials, edges, hardware, methods, mounts, templates}`. |
| `help` | Command reference on demand, without an open document: no arguments lists the command names by scope (`design`, `assembly`, `drawing`, `render`); `command` returns its parameters and help; `scope` makes a repeated name unambiguous. The command tool descriptions stay compact and point here. |
| `project_new` | Create an empty project. |
| `project_open` | Open a `.cabprt` part or a BAZIS model; a `.cabprj` opens with `assembly_open`. |
| `project_import` | Import a BAZIS model as an editable project. |
| `project_save` | Save the part to `.cabprt`. |
| `command` | Run any design command with JSON parameters. Accepts `commands: [{command, params}]` (a batch run as one undo step, all or nothing) and `dry_run: true` (validate without changing the project). |
| `parts` | Parts list with the stable part key, material, cut size and thickness. `summary: true` returns the counts and the parts per material only. |
| `smeta` | Material and hardware estimate. |
| `cut` | Nest parts on sheets; returns sheets and waste. `engine` picks `optimizer` (default) or `greedy`. |
| `export` | Write `cards_html`, `raskroy_xml`, `spec_csv`, `smeta_csv`, `b3d`, `drawings_html`, `obj` (OBJ + MTL + copied textures + manifest, mm) or `gltf`/`glb` (glTF 2.0 PBR scene with instance hierarchy, metres; GLB embeds geometry and textures). `source` reads a `.cabprt`/`.cabprj` by path instead of the open document. |
| `document_pdf` | The printable document as PDF: cover with the client, the two views (closed and open), the cutting maps (always), the illustrated despiece and the cut list. `pages` picks `portada`, `renders` and `planos`. `source` prints a `.cabprt`/`.cabprj` by path instead of the open document. |
| `render_front` | Front PNG (bounding-box preview). `source`, `path` and `return: "path"` work on a file on disk. |
| `render_iso` | Isometric PNG (bounding-box preview). `source`, `path` and `return: "path"` work on a file on disk. |
| `render_photo` | Photorealistic PNG from the native render helper: closed or open doors and drawers. Reads the saved document, so save first. `source` renders a saved file by path; `return: "path"` answers with the path only. |
| `render_blood` | Path-traced PNG still from the external Bloodshot worker (configure `CABINETCRAFT_BLOODSHOT` or `render.blood.command` in settings.json). Exports the scene to GLB, runs `still` and returns the same shape as `render_photo` (inline image or `return: "path"`); `source` renders a saved `.cabprt`/`.cabprj`/`.cabredr` by path. |
| `render_blender` | Cycles path-traced PNG still from the external Blender sidecar (`CABINETCRAFT_BLENDER` or `render.blender.command`, auto-detected). `preset: "draft"` renders 800×500/32 spp; final uses the requested size (1600×1000 default) and 128 spp. `view` accepts `three_quarter`, `front` or `detail`; `staging` accepts `auto`, `room`, `kitchen` or `none`. Same inline-image or `return: "path"` response as `render_photo`. |
| `render_blender_video` | H.264 MP4 orbit video from the Blender Cycles sidecar. Draft is 640×400/24 spp and final is 1280×720/64 spp; `duration` defaults to 4 s at 24 fps. Writes the MP4 plus a poster PNG next to it and returns metadata with both paths, renderer, dimensions and `duration_ms`. |
| `render_blood_video` | Path-traced MP4 video from the external Bloodshot worker: `duration`, `fps`, `move` (`orbit`, `turntable`, `crane`, `static`), `view`, `open`, `samples`, resolution. Returns the output path plus metadata (`renderer`, `width`, `height`, `duration_ms`). |
| `run_script` | Run a BAZIS-Script on the project. |
| `window_connect` / `window_disconnect` | Work on the project open in the GUI. |

The `command` tool is the escape hatch: it accepts the same command names as `cabinetcraft design` (`cabinet.add`, `drawers.add`, `panel.add`, `panel.set`, `object.move`, etc.). `drawers.add` accepts `0` in `heights` for automatic equal fronts (one entry per drawer), and `front.resize {cabinet, front, height}` changes one drawer front and rescales the other fronts of its space. `block.resize {id, width?, height?, depth?}` changes the overall size of a tree block: its panels move and scale along the axes while each board keeps its thickness. Its description no longer embeds the full command reference: `help` returns the command names by scope and, with `command`, the parameters of one command — keeping the tool list compact for every turn.

The shared document tools work with either document open. With a `.cabprj` open, `document_pdf`,
`export`, `render_photo`, `render_blood`, `render_blood_video`, `render_front` and `render_iso` work on the whole project.
Bloodshot tools require a configured worker (`CABINETCRAFT_BLOODSHOT` or `render.blood.command` in
`settings.json`); without it they fail with an error naming both and never fall back to the native helper.
`render_photo` and `render_front`/`render_iso` convert the room to its part project the same way
`Job::open` does for the CLI, so the PDF and the pictures show every placed part. `cut_run`,
`cut_history`, `cut_select` and `budget` already run on the project document; `assembly_parts` lists
the parts with their owner.

Part joints use the stable part keys returned by `parts`: `joint.set {part, over}` makes one part run
outside the other at their joint and resizes both, `joint.clear {part, other}` returns to the method rule,
and `joint.list {part}` reports the joints of a part (carcass panels, nailed back panel and front group) with
the current winner, whether the choice is explicit and the default winner the method gives. The key
`<cabinet>:front` is the front group: all doors and drawer fronts together (a panel over the fronts extends its
depth to the door face and shrinks the fronts at that edge; the fronts over the panel leave the overlay).
Signed oversizes use the same keys: `oversize.set {part, reference, delta}` moves the edge of the part that
faces the reference by `delta` mm in the part's plane (positive grows, negative shrinks) and
`oversize.clear {part, reference}` restores it; the reference part is unchanged. The reference
`<owner>:front` or `<owner>:back` moves the front or back edge of a part along Z without needing a front or
back part to exist. Per-part overrides use
`part.set {key, offset?, material?, edges?, null?}` and `part.clear {key}`: `offset` translates the part in mm,
`material` picks a project board (its thickness reshapes the part across the thickness), and `edges` names
the banded contour segments with `segments`, `clip` and `allowance`. Adding `null: true` to `part.set` turns a generated cabinet part into a null panel: no material, thickness 0, kept as a line and an opening boundary and left out of the cut list, while the cabinet stays a cabinet; free panels use `panel.set {id, null: true}`.

## Library commands

Board materials and edge bandings have a machine-global library in the core (`design::catalog`). It lives next
to the manufacturing methods: `materials.json` and `edges.json` in the config directory
(`~/.config/cabinetcraft`, `%APPDATA%\cabinetcraft`, or `CABINETCRAFT_CONFIG_DIR`). Every project keeps copies of the
entries it uses, so a project never needs the library to build, and an older `.dcraft` loads unchanged.

The `catalog` tool returns every library — materials, edge bandings, hardware, methods, mounts and templates —
in one call; the core command `catalog` does the same through the generic `command` tool. Use it once at the
start of a design instead of reading each library separately.

Manufacturing methods carry a `carcass` rule: `{top?: true|false, back?: true|false, rear_rail?: mm}` (default
top and back on, no rails). An open carcass method — `top: false, back: false, rear_rail: 70` — builds base units
without a top panel or back panel, with 70 mm structural rails between the sides at the back top and bottom and
the gola profile at the top edge (the marble closes the top). ``method.add` and `method.set` validate `rear_rail ≥ 0` and the drawer rules (`top`, `side`, `bottom`, `depth` in mm; `depth` is the box depth, 0 — automatic; `bottom_placement` is `inside` — bottom between the four walls, the default — or `under` — a full-size bottom under the box). A cabinet's `drawer_depth` overrides the method depth, and selecting the drawer or its group in the GUI edits that override. The methods window in the GUI edits the same rules;
the methods window in the GUI edits the three rules. `corner.add` and `corner.set` take `method`, `style`, `handle`,
`handle_length`, `handle_position` and `handle_hardware` with the same rules as `cabinet.add`, so a corner unit
follows the method (including the open carcass rails on both wings), the gola profile on both wings and its handles.
A cabinet's `door_edge` (or `cabinet.set {door_edge}`) gives the door leaves their own edge banding, falling back
to the cabinet `edge` when unset. `method.list` returns `{methods, default}`; `method.default {name|null}` marks or
clears the method new cabinets, wall units and corner units take when a `cabinet.add` or `corner.add` command
leaves `method` out (pass `"method": null` to opt out). Without a mark, a method named “Standard”/“Estándar” is
the default; the methods window has the same selector. A new cabinet or corner unit using a method with a gola
profile starts handleless unless `gola` is given; refreshing the project copy with `method.apply` / `method.use`
moves the gola flag of furniture that followed the old setting when the profile is added or removed.

Drawer shelves and partitions accept relative references: `panel.fill {reference: "top"}` on horizontal panels measures from the cabinet top edge to the shelf top face and `reference: "right"}` on vertical panels from the right edge to the partition right face; `shelf.add {from: "top"}` and `partition.add {from: "right"}` store the same relative references for parametric pieces. `panel.anchor` also takes `edges: [low|high;3]` to anchor the high edge of an axis. Cabinet positions are their **front-left-bottom** corner (the body extends towards negative Z; the front face lies on Z = position.z); older files migrate on load. `panel.fill` panels keep edge anchors to their opening and resize when the cabinet or a shelf/partition moves; `panel.anchor {panel, reference, edge?: low|high, offset?: [dx,dy,dz]}` ties a free panel's low corner to another part's corner, and `panel.anchor.clear` removes it. `panel.dimension {panel, axis: x|y|z, edge?: low|high, reference, reference_edge?: low|high, offset?: mm, percent?: number}` creates or replaces one driving dimension of a panel edge against a reference part edge (without offset it keeps the current position; percent measures from the chosen reference edge towards its opposite edge as a percentage of the reference part size along the axis and follows it on resize); `panel.dimension.remove {panel, axis, edge?}` removes that dimension. In the GUI the toolbar Smart dimension tool picks a free panel and a reference part, one axis at a time, and sets the distance in mm or as a percentage of the reference part size along that axis; Remove dimension and Remove all dimensions clear it.

3D component models live in `~/.config/cabinetcraft/components.json` with their files under `components/`: `component.import {path, name?, category?}` copies a GLB, self-contained glTF or OBJ model into the library and reads its bounds in millimetres (glTF metres are converted); `component.list` and `component.remove {name}` manage it; `component.add {name, position?: [x,y,z]}` places a component in a part document as a furniture object, and in a `.cabprj` project the same command places it as a room instance. Their embedded PBR materials (base colour and metallic/roughness textures, alpha, UVs/normals) are used by the native render helper, the GUI viewports and the glTF/GLB exports, so placed appliances keep their colours and textures in the pictures instead of a flat grey. In the GUI Libraries > 3D components imports and places them; the bundled CC0 samples in `examples/appliances` load with Import examples.

Reusable profiles live in `~/.config/cabinetcraft/profiles.json`: `profile.add {name, panel?: free panel id, note?, color?}` captures a free panel contour and thickness with its pivot at (0, 0); `profile.list` and `profile.remove {name}` manage the library. In the GUI select a free panel and use Properties > Panel > Save as profile, or open Libraries > Profiles and use New profile to draw a closed section from scratch; the window previews the extruded prism and deletes profiles.

The commands are reached through the generic `command` tool. `material.*` works on boards, `edge.*` on edge
bandings; the parameters are identical.

| Command | Parameters | Result |
|---|---|---|
| `material.library` / `edge.library` | — | the whole library, `{"materials": [...]}` / `{"edges": [...]}` |
| `material.library_add` / `edge.library_add` | a full entry, the same fields as in the project | adds or replaces the entry by name; returns the updated library |
| `material.library_set` / `edge.library_set` | `{name, ...fields}` | patches the entry by name and returns the updated library; adds it if missing |
| `material.library_remove` / `edge.library_remove` | `{name}` | deletes it from the library; returns the updated library |
| `material.use` / `edge.use` | `{name}` | copies the library entry into the project (add or replace by name); undoable project edit |
| `material.push` / `edge.push` | `{name}` | copies the project entry into the library, replacing a same-name entry |
| `material.status` / `edge.status` | — | one row per project entry: `{"name": "...", "current": true}` |
| `hardware.library` | — | the whole hardware catalogue, `{"hardware": [...]}` |
| `hardware.library_add` / `hardware.library_set` | a full entry: `name`, `kind`, `article`, `price` and the drilling fields of the kind | adds or replaces the entry by name; returns the updated catalogue |
| `hardware.library_remove` | `{name}` | deletes it from the catalogue; returns the updated catalogue |
| `hardware.use` / `hardware.push` | `{name}` | copies a catalogue entry into the project / a project entry into the catalogue |
| `hardware.status` | — | one row per project entry: `{"name": "...", "current": true}` |

`library_add` and `library_set` are upserts; entries match by name. `current: false` in `*.status` means the
project copy differs from the library entry or the library has no entry with that name. See
`docs/LIBRARIES.md` for the file format, the GUI flow and the migration of existing projects.

`cabinet.add` and `cabinet.set` accept `hinge`, `runner` and `handle_hardware` names; the entry is copied
into the project automatically and its kind is checked (a hinge cannot be used as a runner). Without a
name the built-in entry of the kind is used. The catalogue and its drilling fields are described in
`docs/DOCUMENTS.md`.

### Library rules

- **Library writes are global and not undoable.** `*.library_add`, `*.library_set`, `*.library_remove` and
  `*.push` write the config files immediately and create no project undo step; `undo` in a project does not
  revert them. Only `*.use` is a project edit and goes on the undo stack.
- **Destructive removes need the caller's confirmation.** `*.library_remove` is permanent (no trash, no undo).
  The MCP client, not the server, must ask the user before calling it. Projects keep their copies, but the
  library entry is gone for every future project.
- **Same name, one entry.** `*.push` and `*.library_add` overwrite a library entry with the same name; check
  `*.library` first when a project may carry an older price or texture.

## Mounting commands

Every cabinet carries a mount (`standing`, `anchored`, `french_cleat`, `hanging_rail`, `suspended`,
`adjustable_legs`, `built_in`, `island`) with `mount_clearance`, `mount_height`, `anchor`, `rail` and `cleat`.
`cabinet.add` and `cabinet.set` take these fields; `legs: true` means `adjustable_legs` unless another mount is
set. The read-only checks travel through the generic `command` tool:

| Command | Parameters | Result |
|---|---|---|
| `mount.list` | — | `{types: [{kind, needs_wall, needs_ceiling, hardware}], defaults}` |
| `mount.validate` | `{id}` or a candidate (`mount`, `mount_clearance`, `mount_height`, `anchor`, `rail`, `cleat`, `width`, `height`, `legs`); `wall?` and `ceiling?` are booleans | `{valid, mount, issues: [{code, message, warning}]}` |

`mount.validate` reports `mount-wall`, `mount-ceiling`, `mount-clearance`, `mount-cleat`, `mount-rail`,
`mount-anchor` and `mount-height`, and never mutates the project. `wall` and `ceiling` default to `true` because
a part document has no room; pass `false` when the place has neither. The mounting hardware (`Dowel 8x30`,
`Screw 5x50`, `French cleat 1200`, `Hanging rail 2000`, `Suspension rod`, `Ceiling plate`, `Adjustable leg`) is
counted by `design::hardware`, so it reaches `smeta`, `budget.get` and the project BOM.

## File tools and the concurrent server

The server handles requests with a small pool of workers. The tools of the open document
(`project_*`, `command`, `parts`, `assembly_*`, `cut*`, `budget`, …) take the server one at a time;
the tools that work on a path of their own run together and write under a per-file lock. Replies
are matched by JSON-RPC `id` and may come back in another order. The model can therefore send
several independent calls in one turn — one per module of a kitchen, for example.

| Tool | Input | Output |
|---|---|---|
| `template_build` | `{template, path, material?, overrides?}` — `template` is a `template.list` id or the path of a `.cabprt` to copy; `overrides` are merged over the preset's add parameters (`width`, `height`, `depth`, `doors`, `drawers`, `door_material`, `edge`, …) | `{path, name, parts}` of the `.cabprt` it wrote |
| `part_build` | `{path, base?, name?, commands?: [{command, params}], check?}` — build or edit a `.cabprt` by path; a failing command names itself and leaves the file as it was; `check` (yes by default) adds the model warnings | `{path, name, parts, check}` |
| `project_build` | `{path, name?, client?, items: [...], commands?: [{command, params}]}` — an item is `{path}` (existing part) or `{template, module_path?, material?, rebuild?}` (built into `parts/<name>.cabprt` next to the project when missing), placed with `position`, `rotation` or `next_to: {id, side, gap}`, with `overrides`; an item `{id, sync: true}` refreshes the snapshot of an existing instance from its source and accepts `name`, `position`, `rotation` and `overrides` in the same call; `commands` run on the assembly afterwards | `{path, items: [{id, name, path, position, rotation, synced?}], instances, parts}` |
| `scene` | `{path}` — a `.cabprj` or `.cabprt` | compact JSON: instances with position, rotation, bounds, source and materials, groups and total bounds, or the part count and materials |
| `catalog` | `{}` | every library in one call: `{materials, edges, hardware, methods, mounts, templates}`; read-only and stateless, so it runs in parallel with the other tools |
| `help` | `{command?, scope?}` | command names by scope, or `{matches: [{scope, command, help}]}` for one command; read-only and stateless |

None of these needs an open document, so a kitchen can be built without the `project_new` /
`assembly_open` / save loop: `template_build` or `part_build` the missing modules in parallel, then
one `project_build` with the modules of the library and the new ones, and `scene` to check the
result. `cabinet.add`, `corner.add` and `countertop.add` accept `template: "<id>"`, and
`instance.add` takes the `instance.set` overrides and `next_to` in the same call.

## Furniture templates

`template.list` returns the eight wizard presets (high cabinet, base with drawers, base with doors,
sink unit, oven tower, island, pantry, sliding wardrobe) as
`{templates: [{id, name, part_kind, width, corner_width_z, height, depth, plinth, door_type, door_leaves, doors, drawers, mount, command}]}`.
It is read-only and creates no undo entry; the caller supplies `material` when it builds the part.
`catalog` carries the same list in its `templates` field next to the other libraries.

## Planned high-level tools

The goal is to make the LLM-facing surface intentional instead of exposing only a generic command bus.

| Tool | Input | Output |
|---|---|---|
| `cabinet_create` | width, height, depth, material, plinth, back, doors, drawers, shelves, position, mount, mount_clearance, mount_height, anchor, rail, cleat, style, handle, handle_length, handle_position | cabinet id + summary |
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

## Project and library tools

The core also has project documents (`.cabprj`), the cut and budget workspaces and a part library index;
see `docs/DOCUMENTS.md`. These tools are implemented in `apps/mcp` as thin adapters over
`assembly::execute` (project, cut and budget) and `partlib::Index` (library). One document is open at a
time: with a project document open, the part tools are off and the `assembly_*` tools work.

| Tool | Purpose |
|---|---|
| `assembly_new` | Create an empty project document (name, client). |
| `assembly_open` | Open a `.cabprj`. |
| `assembly_save` | Save the open project document. |
| `assembly_command` | Run a project command with JSON parameters (`instance.add`, `instance.align`, `instance.separate`, `instance.array`, `wall.add`, `ceiling.add`, `run.countertop`, `group.add`, `cut.run`, …), mirroring the core command list. Accepts `commands: [{command, params}]` (a batch, all or nothing). |
| `assembly_parts` | Parts of every instance, wall, floor, ceiling, baseboard and run part in project coordinates, hidden ones included. `summary: true` returns the counts and the parts per material only. |
| `assembly_status` | Source state per instance: `current`, `changed`, `missing`, `invalid`, `snapshot`. |
| `assembly_validate` | Axis-aligned overlaps, changed sources and counts. |
| `cut_run` | Nest the consolidated list and save a run. `engine` picks `optimizer` (default) or `greedy`; the run keeps it. |
| `cut_history` | Saved runs and the selected one. |
| `cut_select` | Choose the run to export. |
| `budget` | Boards (m²), edge banding (m) and hardware (pcs) with prices. |
| `library_reindex` | Rebuild the part library index from its roots. |
| `library_search` | Free text plus category, tag, material and kind facets. |
| `library_tag` | Write categories, tags and description into a part file. |

The `assembly_create`, `assembly_place` and `cut_list` rows in the table above are covered by
`assembly_new`, `assembly_command` and `cut_run`.

Arrangement travels through `assembly_command`: `instance.align` aligns bounding boxes on an edge or
centre, `instance.distribute` evens the gaps between three or more instances, `instance.duplicate`
and `instance.array` copy snapshots and overrides, and `instance.move_group` moves a run.

Room extras also travel through `assembly_command`: `wall.add`/`wall.set` take an optional
`baseboard` and an `openings` list of `{kind?, at, width, height, sill?}` door/window holes,
`ceiling.add`/`ceiling.set`/`ceiling.remove` manage the ceiling slab, and
`run.countertop`/`run.plinth` generate a countertop or continuous plinth over a group.
`instance.separate` pushes an overlapping instance off another along the smaller floor axis.

Groups and visibility travel through `assembly_command`: `group.add`, `group.set`, `group.remove` and
`group.list` manage explicit instance groups, and `instance.visible`, `wall.visible` and
`floor.visible` hide or show one object. Hidden objects stay in the document and in `assembly_parts`;
visibility is a display state, not a deletion.

The model rules carry over to the tools: instance overrides never write the source part, `assembly_save` is
the only write to the project document, and `cut_select` only changes the export target.
`library_reindex` and `library_tag` work on files outside the open document, so the caller should confirm
them with the user first.

## Drawing and render documents

These tools are stateless: the file path is part of every call, so they work while a part or project is
open. See `docs/DOCUMENTS.md` for the `.cabdraw` and `.cabredr` models.

| Tool | Purpose |
|---|---|
| `drawing_new` | Create a `.cabdraw` from a `.cabprt` or `.cabprj` source. |
| `drawing_open` | Read the drawing header and the sheet count. |
| `drawing_command` | Run a drawing command (`sheet.add`, `view.add`, `dimension.add`, `note.add`, `layer.add`, `drawing.bom`, …). |
| `drawing_export` | SVG of one sheet or printable HTML of all sheets; writes `path_out` or returns the text. |
| `renderdoc_new` | Create a `.cabredr` for a part or project source. |
| `renderdoc_open` | Read the render settings. |
| `renderdoc_command` | Change the camera, lights, materials, environment or output settings. |
| `renderdoc_settings` | Compact settings for a render backend. |

Drawing sheets also carry `layers` (named, visible), `title_block` (`standard`, `compact` or
`none`) and `print_scale` (0.1…10); see `docs/DOCUMENTS.md`. `view.add` and `view.set` accept
`kind: mount` for a French-cleat/rail/rod section and `cabinet_dimensions: true` on a front view to
dimension shelf heights and partition positions. Render documents carry an optional
equirectangular `environment` (PNG/JPEG/WebP/HDR) and `environment_intensity`.

## Principles

- **Units:** millimetres.
- **Coordinates:** X right, Y up, Z toward the front (same as the core).
- **Structured output:** return `structuredContent` whenever possible; keep the text summary for humans.
- **Validation:** reject impossible geometry before mutating. Return `isError: true` with a machine-readable code and a human explanation.
- **Undo:** every project mutation must be undoable through the core's undo stack. Library writes (`*.library_*`, `*.push`) are global and deliberately outside it; see "Library rules".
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
