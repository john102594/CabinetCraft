# Documents and workspaces

CabinetCraft has four document extensions. A **part** is one parametric product. A **project** places
parts in a room. A **drawing** lays out views and dimensions of a part or a project. A **render** keeps
the camera, lights and output settings of a picture. All four are wired end to end (core, GUI, CLI and
MCP). The cut and budget workspaces belong to an open document, and the part library is an index over
files; none of them is a file type.

## Document types

| Extension | Document | Format tag | Status |
|---|---|---|---|
| `.cabprt` | Part: one parametric product | `dowel-craft/2` | implemented |
| `.cabprj` | Project: part instances, room, cut and prices | `cabinetcraft-project/1` | implemented |
| `.cabdraw` | Drawing: sheets, views, dimensions and title block | `cabinetcraft-drawing/1` | implemented |
| `.cabredr` | Render: camera, lights, materials and output | `cabinetcraft-render/1` | implemented |

New part files use `.cabprt`. Files saved before the rename (`.dcraft`) are read as parts: the content
and the format tag are the same, only the extension changed.

The extension constants live in `crates/dowel/src/design/mod.rs` (`PART_EXT`, `PROJECT_EXT`,
`DRAWING_EXT`, `RENDER_EXT`). `design::is_part_file` accepts `.cabprt` and `.dcraft`, case-insensitive.

## Part document (`.cabprt`)

One part holds the materials and edge bandings it uses, its cabinets, countertops, corner units, free
panels, manufacturing methods and sliding systems. It also stores the cut run history and the price
overrides of its own estimate. A part never contains another part file: placing parts together is a
project.

The saved JSON is tagged `"format": "dowel-craft/2"`. Older tags `basis-craft/2` and
`basis-craft/1` are still read and normalised to the current tag on load.

### Fronts

`Cabinet.style` is `flat` (default), `gola`, `glass` or `frame`. A frame adds stiles and
rails; glass adds a frame with a glass-labelled panel (the model has no separate glass material, so
the panel shows through only when the door material carries transparency). `handle` is `none`
(default), `bar`, `knob` or `gola`; `handle_length` is the bar length in mm and
`handle_position` is `top` (default), `middle` or `bottom`. Handles add drilling and BOM rows;
a bar handle must leave 60 mm clear on the front. Old files load as flat/none, and the legacy
`gola: true` flag keeps its handleless behavior. `gola_top: false` keeps the gola profile between
the drawer fronts only: a space that reaches the top panel gets no strip above its last front, so the
top front keeps the ordinary door gap to the top.

`fronts` is an optional list of `{index, width?, height?, x?, y?}` overrides keyed by the generated
order: drawer fronts bottom to top, then door leaves left to right. The door/drawer counts stay the
generator; an override resizes or moves one front and must stay inside the cabinet without new
overlaps. Selecting a front in 3D opens its row in the properties panel.

### Mounting

A cabinet records how it is fixed in the room. The fields are optional and are omitted while they hold their
default, so a file written before mounting loads as a standing cabinet.

| Field | Meaning | Default |
|---|---|---|
| `mount` | `standing`, `anchored`, `french_cleat`, `hanging_rail`, `suspended`, `adjustable_legs`, `built_in`, `island` | `standing` |
| `mount_clearance` | gap to the wall or ceiling, mm | `0` |
| `mount_height` | fixing height above the cabinet bottom, mm; `0` — automatic | `0` |
| `anchor` | `{setback?, count?, diameter?}`: wall distance, piece count and screw diameter | `{0, 0 — two per started 600 mm, 5}` |
| `rail` | `{length?, height?, offset?}`: hanging rail, mm | `{0 — cabinet width, 25, 0}` |
| `cleat` | `{length?, height?, offset?}`: French cleat, mm | `{0 — cabinet width, 80, 0}` |

`legs: true` keeps its meaning (the plinth is on adjustable legs). It is the `adjustable_legs` mount unless the
cabinet has another one, so an explicit mount is never overridden; the leg models remain the only legs in 3D
and in the estimate.

| Command | Parameters | Result |
|---|---|---|
| `mount.list` | — | the types with `needs_wall`, `needs_ceiling` and their hardware, plus the default fields |
| `mount.validate` | `{id}` or candidate fields; `wall?` and `ceiling?` are booleans | `{valid, mount, issues}` |

`mount.validate` reports `mount-wall`, `mount-ceiling`, `mount-clearance` (negative, or above 200 mm for a wall
or ceiling fixing), `mount-cleat`, `mount-rail`, `mount-anchor` and `mount-height`. `wall` and `ceiling` default
to `true` because a part document has no room: pass `false` when the place has neither. The command never
changes the project.

Mounting hardware is part of `design::hardware` and therefore of the BOM and the budget: `Screw 5x50` (2 per
started 600 mm of width for `anchored`, 4 per cleat or rail bar, 4 for `built_in`), `French cleat 1200` (one per
started 1200 mm), `Hanging rail 2000` (one per started 2000 mm), `Suspension rod` and `Ceiling plate` (4, or 6
above 1200 mm), `Dowel 8x30` (4 for `built_in`) and `Adjustable leg` (4, or 6 above 1000 mm, only when the leg
models are not already counted). `standing` and `island` add none.

### Hardware catalogue

Hinges, drawer runners and handles live in a global catalogue (`hardware.json` in the config directory),
like materials and methods. Each entry has a name, kind, supplier article, unit, price and the drilling
parameters of its kind: hinge cup diameter, depth and setback plus the plate holes; runner side clearance
and screw offsets; handle hole diameter, depth and spacing. `hardware.library`, `hardware.library_add`,
`hardware.library_set`, `hardware.library_remove`, `hardware.use`, `hardware.push` and `hardware.status`
mirror the material commands.

A cabinet names `hinge`, `runner` and `handle_hardware`; `cabinet.add`/`cabinet.set` copy the entry into
the project (`hardware: [...]` in the part) and check its kind. A missing name uses the built-in entry,
whose dimensions reproduce the builder before the catalogue existed. The parametric cabinet drills the
hinge cup and plate holes into its doors and a runner pair into every drawer box; the count reaches the
BOM and the budget price falls back to the catalogue price when there is no override. The hardware
window (**Libraries > Hardware…**) edits the catalogue, and the cabinet editor picks the hinge, runner
and handle model from the project and the library.

### Furniture templates

The new-part wizard offers eight presets: high cabinet, base with drawers, base with doors, sink
unit, oven tower, island, pantry and sliding wardrobe. A preset fills the part kind, size, plinth,
door and drawer fields and the mount; the user can edit everything afterwards. Presets never name a
material. `template.list` returns them as JSON:

```json
{"templates": [{"id", "name", "part_kind", "width", "corner_width_z", "height", "depth", "plinth", "door_type", "door_leaves", "doors", "drawers", "mount", "command"}]}
```

`command` is `cabinet.add`, `corner.add` or `countertop.add`; the caller supplies `material`. The
command is read-only and creates no undo entry.
### Part identity

Every built part carries a stable `key`: `<owner>:<role>` for template parts (`1:left-side`,
`1:shelf:3`, `1:door:0`) and `tree:<id>` for panels of the object tree. The key is computed at build
time and is not stored; what is stored is the identity it derives from:

- `Shelf.id`, plus `Cabinet.partition_ids`, `Cabinet.drawer_ids` and `Corner.shelf_ids`, parallel to
  their value lists. Assigned on load and kept in sync by the commands, so inserting or removing another
  element never retargets an existing part.
- Fixed roles (sides, bottom, top, plinth, back) and door ordinals need no stored id.

All four fields are optional on read: a file saved before they existed loads unchanged and gains ids on
load. The `parts` command returns the key of every row.

Per-part edits live in `Project.part_edits`, a list keyed by that same key. Priority overrides
(`priority_over`) are the first kind: `joint.set` stores who runs outside at a joint and removes the
opposite relation, `joint.clear` drops it, and build rejects cycles with `priority cycle: …`. Joints are the
carcass sides against top and bottom, any carcass panel against the nailed back panel (`<cabinet>:back`, not
when the back sits in grooves) and against the virtual front group (`<cabinet>:front`, all doors and drawer
fronts together). A panel over the fronts extends its depth to the door face and shrinks the fronts at that
edge; a panel over the back extends backwards and shrinks the back at that edge. Entries for parts that no
longer exist, and references to them, are pruned after every successful build, so deleting a part also
deletes its edits; the front group key stays while the cabinet has fronts. Deleting a tree panel or block also
drops the fasteners that used any of its panels (`prune_fasteners`), so no orphan fastener survives a delete.
Signed oversizes (`oversize`) are the second kind: `oversize.set {part, reference, delta, axis?}` moves the edge of
the part that faces the reference by `delta` mm in the part's own plane — positive grows, negative shrinks,
`0` removes the edit — and `oversize.clear` drops it. `axis: x|y|z` picks the edge when the reference
overlaps the part in both directions (a door or drawer front against a side panel); generated fronts also
offer oversize rows against the sides, partitions, shelves and neighbouring fronts. The reference `<owner>:front` or `<owner>:back` of the
part's own owner moves the front or back edge along Z directly, even when no such part exists. The reference
part never changes, and an oversize never changes the thickness. The same list carries the per-part overrides: `offset` (a
translation in mm), `material` (a board from the project, with its thickness) and `edges` (the banded
contour segments, banding name, trim and allowance). `part.set` merges them and `part.clear` drops every
override of a part; the build applies offsets, material and banding before drilling.

## Project document (`.cabprj`)

A project stores:

- `name`, `client` and free-text `notes`;
- `instances`: placed parts;
- `walls` and `floors`: the room;
- `ceiling`: an optional ceiling slab;
- `run_parts`: countertops and plinths generated over groups;
- `groups`: explicit groups of instances (runs);
- `cut`: optimisation runs and the selected one, each with the engine that nested it;
- `prices`: estimate overrides.

Ids are unique across instances, walls, floors and groups. The format tag is `cabinetcraft-project/1`; a file
with another tag is refused.

### Instances: snapshot plus overrides

Each instance embeds a full copy of the part at the moment it was placed, so the project opens even
when the source file is gone. Editing an instance never writes the part file: it changes the
embedded copy or an override.

```text
Instance
  snapshot    the part file as it was, with materials, cabinets and everything else
  source      path, uid and content hash of the part file
  position    [x, y, z] in project coordinates, mm
  rotation    degrees around Y (up)
  overrides   width, height, depth and component materials
```

| Override | Effect on the snapshot |
|---|---|
| `cabinet` | cabinet id the other overrides apply to; absent — the first cabinet |
| `width`, `height`, `depth` | overall size of that cabinet, mm; must be positive |
| `materials.body` | carcass board (`material`) |
| `materials.door` | door and front board (`door_material`) |
| `materials.back` | back panel board (`back`) |
| `materials.edge` | edge banding (`edge`) |

Material overrides must name a material or edge banding already copied into the snapshot; an unknown
component or a missing name is refused. Only one cabinet per instance can be overridden; place a
second instance for another cabinet of the same part. `instance.set` with `null` clears a size or
material override; `instance.reset` clears all of them.

### Frozen by default

The source record keeps the file path, the part `uid` and the content hash at placement. The instance
stays on its snapshot until it is explicitly synced; a changed file is never picked up silently.

`instance.status` reports one state per instance:

| State | Meaning |
|---|---|
| `current` | the source file parses and its hash matches the snapshot's |
| `changed` | the source file parses but its hash differs |
| `missing` | the source file does not exist |
| `invalid` | the source file exists but cannot be read or parsed |
| `snapshot` | the instance has no source path; it travels with the project |

`instance.sync {id}` reloads the source into the snapshot and updates path, uid and hash. The
overrides are kept and revalidated against the new snapshot. `instance.sync_all {only_changed}`
does the same for every instance; with `only_changed` (the default) it skips the ones already
`current`. A file that no longer parses leaves the instance as it was, with a structured error.

The content hash is computed over the saved JSON. Any edit to the part file changes it — including a
new description, tag or uid — so a metadata-only edit also shows as `changed`.

### Room surfaces

Room tools draw in plan: points are `[x, z]` pairs in millimetres.

- **Wall.** A polyline chain, extruded up along Y from `base` to `base + height`. One panel is built
  per segment: length from the segment, height from the wall, thickness across. Zero-length segments
  are skipped. A chain with more than two points numbers its segments after the wall name. An
  optional `baseboard` adds a skirting panel on each segment. `openings` is a list of
  `{kind: door|window, at, width, height, sill}` holes; the wall is split into piers, lintel and sill
  panels around each hole, and validation refuses overlapping holes or a hole crossing a segment.
- **Floor.** A closed polygon, extruded down from `top` by `thickness`. One panel per floor.

Walls and floors become ordinary parts, so they appear in the parts list, cut list, estimate and
exports like any other panel.

### Room extras

A wall can carry a skirting board: `baseboard {height, thickness, material}` (optional, omitted
when absent), built along each segment on the wall's +Z face. The assembly can carry one optional
`ceiling {id, name, height, thickness, material}`: a slab over the plan extent of the floors (or the
wall points when there is no floor), thickness downward from `height`.

`run_parts` stores countertops and plinths generated over an explicit group:
`{id, name, kind: "countertop"|"plinth", group, material, origin, size}`. The box is computed at
generation time; call `run.countertop` / `run.plinth` again to refresh it after moving members.
Repeating the call with the same kind and name replaces the stored object instead of duplicating it.

### Groups and visibility

A group is an explicit list of placed instances: a run that moves, cuts and renders as one. It is not
`instance.join` — joining aligns two instances, while a group names a set the run-level tools act on.

```text
Group
  id          unique in the document, in the same id space as instances, walls and floors
  name        free text; may be empty
  members     instance ids, in group order
  visible     whether the group is shown; default true
```

Members must be existing instance ids and cannot repeat. The list is validated before anything
changes, so a refused update leaves the group as it was. Removing an instance drops its id from every
group and keeps the group even when it becomes empty; `group.remove` deletes the group itself. Groups
may overlap: an instance can belong to more than one.

`Instance`, `Wall` and `Floor` each carry a `visible` flag. It defaults to true, is saved in the file
and old projects without it load as visible. Visibility is a display state, not a deletion: a hidden
object stays in the document, the parts list, the cut list and the estimate. `instance.visible`,
`wall.visible` and `floor.visible` set it.

`project.info` counts groups alongside instances, walls and floors.

### Project commands

Reached through `assembly::execute`; the GUI and MCP call the same entry point. The CLI has no project
commands yet.

| Command | Purpose |
|---|---|
| `project.metadata` | set name, client and notes |
| `instance.add` | place a `.cabprt` (or `.dcraft`) as a frozen snapshot |
| `instance.set` / `instance.reset` / `instance.remove` | change overrides, clear them, remove |
| `instance.sync` / `instance.sync_all` | update snapshots from their source files |
| `instance.status` | source state per instance |
| `wall.add` / `wall.set` / `wall.remove` | plan polylines, baseboards and door/window openings |
| `ceiling.add` / `ceiling.set` / `ceiling.remove` | one ceiling slab over the room |
| `run.countertop` | `{group, material, thickness?, overhang?, name?}` — countertop over a run |
| `run.plinth` | `{group, material, height?, name?}` — continuous plinth under a run |
| `floor.add` / `floor.set` / `floor.remove` | plan polygons |
| `instance.visible` / `wall.visible` / `floor.visible` | show or hide one object |
| `group.add` / `group.set` / `group.remove` / `group.list` | explicit instance groups and their members |
| `instance.align` | `{ids, edge}` — align bounding boxes on `left`, `right`, `center_x`, `back`, `front`, `center_z`, `bottom`, `top` or `center_y` |
| `instance.distribute` | `{ids (at least three), axis: x\|z, gap?}` — even gaps or a fixed gap along one floor axis |
| `instance.duplicate` | `{id, position?, rotation?}` — copy an instance with its snapshot, source and overrides |
| `instance.array` | `{id, rows?, cols?, dx, dz}` — grid of copies, 1…20 per axis |
| `instance.move_group` | `{group, delta: [x,y,z]}` — move every member of a group |
| `instance.separate` | `{id, from, axis?: x\|z, gap?}` — push an overlapping instance off another along the smaller floor overlap |
| `project.validate` | axis-aligned overlaps, door and drawer clearances, changed sources and counts |
| `project.info` | counts, groups, ceiling/run parts and overall bounds |

`project.validate` uses the bounding box of each instance's built parts and reports pairs that overlap; it also reports a door that cannot swing or a drawer that cannot pull out because a wall or another instance is in the way (a conservative square of the door width in front of it)
on all three axes, with a tolerance in mm. It is a first check, not a clearance or door-travel test.

## Drawing document (`.cabdraw`)

A drawing is its own document. It points at one `.cabprt` or `.cabprj` source, keeps the layout
choices and regenerates the sheets from the built geometry on demand; no bitmap is stored.

```text
Drawing
  name, client
  source        .cabprt or .cabprj
  sheets[]
    name, size (mm), title, designation, material, order, scale, print_scale
    title_block   standard | compact | none
    layers[]      name, visible
    views[]       kind, position, width, label, instance, cabinet, cabinet_dimensions, layer
    dimensions[]  kind, from, to, via?, points[], offset, text, layer
    notes[]       text, layer
```

| Field | Meaning |
|---|---|
| `size` | sheet size in mm; A4 landscape 297 × 210 by default |
| `scale` | printed as `Scale …` in the title block; `1:10` by default |
| `print_scale` | size of the printed sheet, 0.1…10; 1 by default |
| `title_block` | `standard` (default), `compact` or `none` |
| `layers[]` | named layers with a `visible` flag; empty — the default layer |
| `views[] / dimensions[] / notes[] .layer` | layer name; empty — the default layer |
| `views[].kind` | `front`, `top`, `side`, `isometric` or `mount` |
| `views[].cabinet` | mount view: cabinet id in the source; empty — the first cabinet |
| `views[].cabinet_dimensions` | front view: dimension shelf heights and partition positions; false by default |
| `views[].position` | top-left corner of the view area on the sheet, mm |
| `views[].width` | width of the view area, mm; the parts are fitted into a 60 mm tall band |
| `views[].instance` | empty — every part; otherwise only the parts of that project instance |
| `views[].label` | caption under the view; empty — the view kind |

A `mount` view sections the selected cabinet's mount: wall, cabinet back, cleat/rail or rod, screws and the clearance, profile, thickness and mount-height dimensions. A front view with `cabinet_dimensions` adds the shelf bottoms measured from the cabinet bottom and the partition left faces measured from the cabinet left edge; both use the view projection and print real millimetres.
| `dimensions[].kind` | `aligned` (default), `horizontal`, `vertical`, `radial`, `diametral`, `angular`, `chain` or `baseline` |
| `dimensions[].from`, `to` | measured segment in sheet coordinates, mm; radial/diametral use `from` as centre and `to` on the circle; angular uses `from → via → to`; chain/baseline use `from`, `points[]` and `to` |
| `dimensions[].via` | angular vertex, sheet mm |
| `dimensions[].points` | intermediate chain/baseline points, sheet mm |
| `dimensions[].offset` | distance of the dimension line from the measured segment, mm (6 by default); the angular arc radius (minimum 2 mm) |
| `dimensions[].text` | override text; empty — the measured distance in mm |
| `notes[]` | `{text, layer?}` free-text lines in the lower-left area of the sheet; old bare strings load as default-layer notes |
| `bom` | print the bill of materials table; false by default |

### Bill of materials

A sheet can print a bill of materials above the title block. `Sheet.bom` is false by default;
`drawing.set {sheet, bom}` turns it on. Rows group the source parts by name, material, size and
thickness (sizes rounded to 0.1 mm), sorted by material, name and size. The table shows name,
material, size and quantity, up to 20 rows plus an overflow line. `drawing.bom` returns the same rows
as `{rows: [{name, material, size: [w, h, t], qty}]}` without building the SVG.

### Title block

The SVG draws the title block at the bottom right of every sheet (185 × 55 mm): the designation (or
the title when the designation is empty), the title, the drawing name and client, the scale and the
sheet number. `title_block` selects the `standard` layout, a `compact` one or `none`.
`material` and `order` stay in the document for adapters and are not printed by the current SVG.

### Layers and print scale

Views, dimensions and notes can carry a layer name; invisible layers are skipped from the SVG and
the preview. `layer.add`, `layer.set` and `layer.remove` manage them; removing a layer returns its
elements to the default layer. `print_scale` multiplies the SVG physical size. The PDF keeps an A4
landscape page and scales the drawing inside it about the top-left corner, so a non-unit print scale
leaves paper blank instead of changing the page size.

`Drawing::svg(sheet)` builds one sheet; `Drawing::html()` embeds every sheet in a printable page.
`source_parts()` reads the source file: a project contributes the built parts of all its instances,
and a view with `instance` keeps only the parts of that instance.

### Drawing commands

Reached through `drawing_doc::execute`; the CLI and MCP call the same entry point.

| Command | Purpose |
|---|---|
| `drawing.get` | the whole drawing as JSON |
| `drawing.set` | `{name?, client?, source?, sheet?, bom?, title_block?, print_scale?}` — title, source, BOM, title block and print scale |
| `sheet.add` | `{name?, size?: [w,h], title?, designation?, material?, order?, scale?, title_block?, print_scale?} → {id}` |
| `sheet.set` / `sheet.remove` | change the sheet fields / delete a sheet |
| `layer.add` / `layer.set` / `layer.remove` | named layers and their visibility |
| `view.add` | `{sheet, kind: front\|top\|side\|isometric\|mount, position?: [x,y], width?, label?, instance?, cabinet?, cabinet_dimensions?, layer?} → {id}` |
| `view.set` | `{sheet, id, kind?, label?, position?, width?, instance?, cabinet?, cabinet_dimensions?} → {id}` |
| `view.remove` | `{sheet, id}` |
| `dimension.add` | `{sheet, from: [x,y], to: [x,y], kind?: aligned\|horizontal\|vertical\|radial\|diametral\|angular\|chain\|baseline, via?: [x,y], points?: [[x,y]], offset?, text?, layer?} → {id}` |
| `dimension.remove` | `{sheet, id}` |
| `note.add` | `{sheet, text, layer?}` |
| `drawing.svg` | `{sheet} → {svg}` |
| `drawing.bom` | `{rows: [{name, material, size: [w, h, t], qty}]}` |
| `drawing.html` | every sheet → `{html}` |

Ids are unique across sheets, views and dimensions of one drawing (`Drawing::next_id`). The title block prints the sheet position (1, 2, …), not the internal id. `drawing export` writes SVG (one sheet), HTML (all sheets) or PDF (one sheet); `--sheet` selects the sheet.

`cabinetcraft document` writes the printable document of a model as one PDF: the cover with the client,
the two views on one sheet (the closed model and its fronts open), the cutting maps (always), the
illustrated despiece and the cut list (rows grouped by equal dimensions, material, edge banding and
observation, with a `Cant.` quantity column). `--client` names the client; `--pages portada,renders,planos` leaves sheets out; `--renders
cerrado.png,abierto.png` gives the pictures when the render helper is not available. Every page is an SVG
whose root declares its sheet size, so the writer lays A4, A3 and every other size out as declared.

The CLI job commands `cut`, `drawings`, `document`, `spec`, `smeta`, `check`, `obj` and `raskroy` accept a `.cabprj`: the project is converted to a part project with `Assembly::to_part_project` and the same job pipeline runs over every instance, wall, floor and run part.

## Render document (`.cabredr`)

A render document keeps what a render needs to be reproducible: the source, the camera, the lights,
material overrides and the output settings. It does not contain the picture; a render backend receives
`RenderDoc::settings()` and produces the raster.

```text
RenderDoc
  name, source
  width × height     pixels, 2400 × 1500 by default
  preset             studio by default; wall-floor, transparent, detail
  camera             yaw, pitch, target, zoom, projection
  exposure, white_balance
  environment, environment_intensity, safe_frame
  shadows, ceiling, background
  lights[]           kind, at, intensity, color, shadows
  materials          material name → texture path or colour
```

| Field | Meaning |
|---|---|
| `camera.yaw` / `pitch` | degrees around the vertical axis and above the horizon; 35° / 20° by default |
| `camera.target` | point the camera looks at, project mm |
| `camera.zoom` | relative zoom factor (1 fits the model); absent — fit |
| `camera.projection` | `perspective` (default) or `orthographic` |
| `exposure` | EV added to the lights, −5…5; 0 by default |
| `white_balance` | colour temperature in kelvin, 2000…12000; 6500 by default |
| `environment` | equirectangular PNG/JPEG/WebP/HDR path, resolved like `source`; loaded by the helper |
| `environment_intensity` | 0…4; 1 by default |
| `safe_frame` | draw the title-safe frame; false by default |
| `lights[].kind` | `sun` (direction in `at`) or `point` (position in `at`) |
| `lights[].intensity` | 0…10 |
| `lights[].color` | RGB |
| `preset` | free-form name for the backend; studio, wall-floor, transparent and detail are the intended ones |
| `materials` | source material name → texture path or colour override |

A new document starts with one sun light. Validation refuses a picture smaller than 320 × 200, a
camera pitch outside −89.9…89.9°, a light intensity outside 0…10, an exposure outside −5…5 EV, a
white balance outside 2000…12000 K and an environment intensity outside 0…4; `RenderDoc::load`
validates the document it reads. `settings()` returns the compact JSON a backend consumes.

The CLI and the render window produce a PNG through the external `cabinetcraft-render` helper. The render window has **Closed + open** enabled by default: it writes `<base>-closed.png` and `<base>-open.png`, forcing doors and drawers to 0 and 1; turn it off for the single picture saved in the document.
A `.cabprt` source is rendered directly; a `.cabprj` source is converted to a temporary free-panel
part project (`Assembly::to_part_project`) so the same helper renders the assembled room, and the
temporary file is removed afterwards. Placed 3D components keep their furniture source path in the
conversion and the helper renders them with their own PBR materials and embedded textures. The helper consumes the size, camera and projection, shadows, ceiling, opening, exposure, white
balance, safe frame and the equirectangular environment map. The preset, background and
light/material overrides stay in the document for the native renderer; without an environment the
helper keeps its procedural studio lighting. Radiance `.hdr` images keep float radiance; `.exr` decoding is not enabled yet. The
render tab preview is always parallel, so a perspective document only changes the PNG.

### Render commands

Reached through `render_doc::execute`; the CLI and MCP call the same entry point.

| Command | Purpose |
|---|---|
| `render.get` | the whole render document as JSON |
| `render.settings` | compact settings for a backend |
| `render.set` | `{name?, source?, width?, height?, preset?, shadows?, ceiling?, background?: [r,g,b], open_doors?: 0…1, open_drawers?: 0…1, projection?: perspective\|orthographic, exposure?: -5…5, white_balance?: 2000…12000, environment?: path\|null, environment_intensity?: 0…4, safe_frame?: bool}` |
| `camera.set` | `{yaw?, pitch?, target?: [x,y,z], zoom?: relative factor (1 fits) \| null}` |
| `light.add` | `{name?, kind: sun\|point, at?: [x,y,z], intensity?, color?: [r,g,b], shadows?} → {id}` |
| `light.set` / `light.remove` | change a light / delete it by id |
| `material.set` | `{name, value}` — texture path or colour override |
| `material.remove` | `{name}` |

## Part library index

The part library is an index over files, not a document. `partlib::Index` keeps a SQLite database
that `reindex` rebuilds from the part and project files; deleting it loses nothing. Besides the
file-derived columns, the `entries` table stores three index-only annotations: `thumbnail`,
`favorite` and `collection`. They are not written to `.cabprt` or `.cabprj`, and `reindex` keeps them
for paths it already knows. `set_favorite`, `set_collection` and `set_thumbnail` update one row.
The GUI library filters by favorites and collection and saves both from the selected entry.
`Index::index_file` refreshes one just-saved part or project without a full reindex, and
`partlib::under_root` tells whether its path is inside a root; the desktop app calls both after Save.

## Autosave and version history

The desktop app snapshots the active document every two minutes while it has unsaved changes; the
snapshot is written under the config directory in `versions/<document-key>/` and never touches the
document or its file. The newest 20 snapshots per document are kept, and identical text is not
stored twice. Restoring writes the version to a new file beside the live document and opens it;
the live file is never replaced. `autosave` (default true) and `autosave_minutes` (default 2) live in
the GUI settings.

## Coordinate convention

The core is Y-up, millimetres:

- X to the right,
- Y up,
- Z toward the front.

A cabinet's `position` is its front-left-bottom corner: the body extends towards negative Z and the
front face lies on Z = `position.z`. Files of format 2 and older stored the back corner; loading them
moves the anchor forward by the cabinet depth so the body stays where it was. Format 3 stores the front
anchor. Free panels inside a cabinet keep their local construction coordinates and can be tied to another
part's edge with the project's `panel_anchors` (`panel.anchor {panel, reference, edge, offset}`); panels
filled into an opening carry anchors to their boundary parts and resize with them.

Front views use X and Y. Room tools draw in plan, the X–Z plane, and extrude along Y: walls go up
from their base, floors go down from their top. Instance rotation is around Y, in degrees,
counter-clockwise seen from above. Plan data is never treated as XY then mapped to a Z height.

## Cut workspace

The cut workspace is part of a document, not a file type. Both `.cabprt` and `.cabprj` save it in a
`cut` field: optimisation runs plus the selected one.

The list is derived from the built parts, so instance overrides, walls and floors are already
included. Identical parts are grouped by material (article number stripped), thickness, cut length,
cut width and grain, and counted.

| Command | Purpose |
|---|---|
| `cut.plan` | the consolidated list with part count and area |
| `cut.run` | nest the list and save a run |
| `cut.history` | saved runs and the selected one |
| `cut.select` | choose the run for export |
| `cut.remove` | delete a run; selecting falls back to the last remaining |
| `cut.refresh` | re-nest every kept run against the current list, keeping its settings |

A run is nested per material: every board uses its own sheet size, kerf and trim (from the
material copy, falling back to the run settings), so carcass and door materials never share a
sheet. The run stores one `BoardRun` per material with its parameters, groups and layout; totals
and usage are aggregated. A new run is selected automatically. `cut.refresh` keeps the parameters
and the name, and replaces the groups and layouts, so old runs follow model changes instead of
going stale.

## Budget workspace

The budget is a view over the built parts, not a document of its own. It has four row kinds:

| Kind | Quantity | Unit | Default price |
|---|---|---|---|
| Board | panel area | m² | material price per m²; a per-sheet price is divided by the sheet area |
| Edge | banded segment lengths plus allowance | m | edge banding price per metre |
| Hardware | counts from the built model | pcs | 0 unless a price is set |
| Cutting | sheets of the selected cut run | sheets | 0 unless a price is set |

Price overrides are stored in the document under stable keys: `board:Name`, `edge:Name`,
`hardware:Name` and `cut:Name` (the cutting row is called `Cutting`). `budget.get` returns the
rows, total and weight; `budget.set_price` and `budget.clear_price` take `kind` (`board`, `edge`,
`hardware` or `cut`), `name` and `price`. A missing override falls back to the material or edge
banding copy embedded in the part.

A project consolidates every instance: materials and edge bandings are merged by name, hardware
counts are summed, and the project's price overrides apply to the whole estimate.

## Part library

The part library catalogs saved documents for reuse. **The files are the source of truth.** The
index is a convenience that can be deleted and rebuilt at any time.

| Piece | Location |
|---|---|
| Part and project files | the roots chosen by the user |
| SQLite index | `library.sqlite` in the config directory |
| Roots | `library-roots.json` in the config directory |

The index has one row per file: path, kind (part or project), uid, name, client, categories, tags,
description, overall width/height/depth, materials, modification time and content hash. Metadata
lives inside the part — `uid`, `categories`, `tags` and `description` are normal part fields — so a
part keeps its identity and classification when it is copied to another machine.

Reindex (`partlib::Index::reindex`; `library_reindex` in MCP) walks the roots, parses
`.cabprt`/`.dcraft` and `.cabprj` files, inserts
or updates their rows and forgets rows whose file disappeared under a scanned root. Hidden folders,
`target` and `node_modules` are skipped. Files that are not parts or projects, and documents that do
not parse, are counted as skipped, not as errors. Rows outside the roots are left alone.

Search takes free text over name, description, categories, tags and materials (every word must
match) plus exact facets: `category`, `tag`, `material`, `kind` and a result `limit` (200 by default).
`Index::set_metadata` writes categories, tags and description into the part file, ensures its uid and
refreshes the row; `Index::forget` removes one row and leaves the file.

Desktop app: **File > Save to library…** writes the open part into a chosen folder, adds the folder to
the roots and indexes the file in one step. **Libraries > Library folders…** lists the roots, adds one
with a folder picker, removes one and reindexes. The project **Library** tab renders a 480 × 360 PNG
preview with the existing render helper, stores its path through `set_thumbnail` and shows it next to
the selected entry; the preview is cached under `library-thumbs/` in the config directory.

## Compatibility rules

- Save parts as `.cabprt`; read `.dcraft` as a part with the same format.
- Do not change the `dowel-craft/2` tag, rename fields or change their meaning in a way that breaks
  an existing `.dcraft`. New fields are optional and defaulted.
- Empty new fields (uid, categories, tags, description, cut, prices) are omitted on save, so a part
  that does not use them serialises as before.
- A part saved for the first time gains its uid. Otherwise an untouched file serialises as before; an
  older format tag is normalised to `dowel-craft/2`.
- Projects are `.cabprj`, tag `cabinetcraft-project/1`. Their embedded snapshots carry the part's
  `dowel-craft/2` content unchanged.
- Drawing documents are `.cabdraw`, tag `cabinetcraft-drawing/1`; render documents are
  `.cabredr`, tag `cabinetcraft-render/1`. Both refuse another tag on load.

## Status

Implemented in the core:

- `assembly.rs`: project model, instance overrides and sync, walls and floors, project commands.
- `cut.rs`: consolidated groups, runs, history and refresh, used by parts and projects.
- `budget.rs`: board, edge, hardware and cutting rows with price overrides, used by parts and projects.
- `partlib.rs`: SQLite index, reindex, search facets, roots and metadata writing.
- `drawing_doc.rs`: `.cabdraw` sheets, views, dimensions, notes, title block, SVG and HTML.
- `render_doc.rs`: `.cabredr` camera, lights, material overrides, output settings and validation.
- `design::Project` stores `cut`, `prices`, `uid`, `categories`, `tags` and `description`.
- Tests in the modules, in `crates/dowel/tests/documents.rs` and in
  `crates/dowel/tests/drawing_render.rs`.

Implemented in the adapters:

- GUI: the **New document** wizard offers Cabinet, Project, Drawing and Render cards, then asks for
  the parameters (dimensions, material, doors/drawers or name/client/source) before creating the
  file. The part editor saves `.cabprt` and reads `.dcraft`. A `.cabprj` opens in its own project
  window with Instances, Room, Cut, Budget and Library tabs, a 3D preview and join buttons.
  Instances: an icon toolbar aligns the selection on X/Z/Y (2+ selected), the distribute icon opens
  a popup to its left with axis, fixed gap, Apply and Undo (3+ selected), and right-clicking the
  instance list groups the selection or ungroups a group. Changed source parts show one compact
  prompt to update all or keep the embedded snapshots (with a collapsed Details list for individual
  updates); missing or invalid sources stay as red lines. The left column keeps independent
  scrollable instance-list and properties panes, with the Add model header above the list. Room:
  the plan auto-fits and centres the whole room on tab entry and on rect resize until the zoom is
  edited by hand, and the Fit button refits it. `.cabdraw` and `.cabredr` open in their own sheet and
  render windows.
- MCP: `assembly_new`/`open`/`save`/`command`/`parts`/`status`/`validate`, `cut_run`/`history`/
  `select`, `budget` and `library_reindex`/`search`/`tag`. `drawing_new`/`open`/`command`/`export`
  and `renderdoc_new`/`open`/`command`/`settings` work on the document files. One document is open at
  a time; with a project document open, the part tools are off. See `docs/MCP.md`.
- CLI: `drawing new|export|<command>` and `renderdoc new|settings|render|<command>` work on the same
  files.

Still pending:

- The render helper consumes size/camera/shadows/ceiling; preset, background and light/material
  overrides wait for the native backend.
- Automated tests for the project, drawing and render windows.
