# Rendering

## Goal

Give CabinetCraft a professional render path without making Blender a hard dependency of the CAD core.

## Architecture

```
Project/Assembly
  -> RenderRequest (backend, preset, camera, resolution, materials)
  -> RenderBackend
       -> BlenderBackend (sidecar, first implementation)
       -> WgpuBackend  (native PBR, later)
  -> RenderResult (files, warnings)
```

`crates/dowel` owns the export and the `RenderRequest` model. Blender is invoked as an external process; it is not linked into the application.

## Available now: native PNG helper (three-d)

`apps/render` is a small `cabinetcraft-render` binary that loads a `.cabprt` part (legacy
`.dcraft` files are read the same way) or a `.cabprj` project converted to a temporary
free-panel part project, builds the same parts and placed 3D components as the viewports
and renders a studio image with three-d/OpenGL. It is a separate process, so the design
viewport stays on wgpu and the CLI/GUI do not link a second windowing/OpenGL stack.

- **Framing:** an orbit camera fitted to the actual vertices (not the bounding-box
  corners), so L-shaped kitchens fill the frame. Default 38° yaw, 22° pitch, 35°
  vertical field of view, 5% air around the silhouette. When the ceiling is on,
  the camera is lowered until it sits inside the room, so a high orbit cannot look
  down through the slab.
- **Quality:** PBR (`PhysicalMaterial`), Cook-Torrance GGX, ACES tone mapping,
  sRGB output, 3× supersampling by default (2400×1500). Whites are kept below
  clipping; only small specular highlights reach 255.
- **Lights:** by default IBL from a procedural studio environment plus a warm key,
  a cool fill, a rim, two large unattenuated point lights used as softboxes and a
  warm upward bounce that lights the ceiling like a real room. An equirectangular
  `--environment` replaces the dome; `--environment-intensity` scales it. PNG, JPEG,
  WebP and Radiance `.hdr` panoramas load; HDR keeps float radiance above 1.0 so
  windows and softboxes drive specular highlights instead of clipping. The key
  light owns a 4096² shadow map.
- **Background:** a straight vertical plaster wall, a straight cream porcelain
  floor and a thin rectangular skirting board. There is no cove and no curved
  wall/floor transition. The optional plain ceiling closes the room from above.
- **Window:** a winit 0.28 window with `with_visible(false)` passed to
  `three_d::Window::from_winit_window`, so batch renders do not flash.

```sh
cargo build -p cabinetcraft-render
cargo run -p cabinetcraft -- render project.cabprt -o project.png \
  [--width 2400] [--height 1500] [--view yaw,pitch] [--ss 3] \
  [--front | --detail] [--target x,y,z] [--zoom 2] \
  [--exposure -5..5] [--white-balance 2000..12000] [--safe-frame] [--orthographic] \
  [--environment path] [--environment-intensity 0..4] \
  [--no-shadows] [--no-ceiling]
```

`cabinetcraft render` also accepts a `.cabprj` project and converts it to the temporary part
project after placing its components, so the assembled room and its appliances share one picture.

The GUI has the same action through **File → Export**:

- **Render settings…** opens the dialog described below;
- **Render image (PNG) beside the project** uses those settings and writes
  `<project>.png` (or `<project>-front.png` / `<project>-detail.png`);
- **Render 3 views** writes `<project>-34.png`, `<project>-front.png` and
  `<project>-detail.png` next to the `.dcraft`.

It saves pending edits first and reports the paths in the status bar.

Both adapters look for the helper next to the running binary; `CABINETCRAFT_RENDER`
overrides the path. The helper needs an OpenGL 3.3 context and a display server
(Wayland or X11); offscreen EGL/headless rendering is not wired yet.

### Materials

Board names map to a small palette that controls albedo, roughness and metalness:

| Name contains | Look |
| --- | --- |
| taupe | warm taupe, roughness 0.55 |
| blanco / white | warm off-white, matte roughness 0.50 |
| brillante / gloss / lacado | white, roughness 0.10 |
| mesada / counter / granito | neutral grey, roughness 0.26 |
| nogal / walnut | dark walnut, roughness 0.46 |
| roble / oak / madera | light oak, roughness 0.46 |
| gris / grey | neutral grey, roughness 0.50 |
| negro / black | near-black, roughness 0.38 |

Names are matched case-insensitively. Unknown names fall back to the warm
off-white board.

A project material with an explicit `color` uses that RGB as its albedo; the
name palette is only the fallback when the material does not name one. This is
how a one-off colour (or a new library entry) reaches the picture. A material
with an explicit `gloss` percentage (0–100 %, 0 = matt) uses that finish directly:
roughness is `1 − gloss/100`, floored at 0.06. Without a percentage, roughness
follows the name (`brillante`/`brillo`/`gloss`/`lacado`, `satin`/`seda`).

### Textures

A project material may point at an image through `texture` and define the tile
size with `texture_size` (mm). The renderer:

1. resolves the path (absolute, or relative to the `.dcraft` directory);
2. decodes PNG, JPEG or WebP with the `image` crate;
3. uploads it as a repeatable `CpuTexture` with linear filtering, mipmaps and
   anisotropy;
4. divides the millimetre UVs by the tile size, so two panels share the same
   grain grid;
5. multiplies the scan by an 18% palette tint, which keeps white boards neutral
   and gives pale oak scans a little warmth;
6. falls back to the palette and prints a warning if the file cannot be read.

Missing `texture_size` defaults to 1000 × 1000 mm. The texture is not copied into
the project: moving the project to another machine keeps the paths relative and
they must resolve there as well.

### 3D components and hardware

Placed component models (GLB/glTF/OBJ `Furniture` objects, such as refrigerators, ovens,
microwaves and dishwashers) are part of the native render too. The helper reads each model's
material groups and draws them with their own base-colour texture/factor, metallic/roughness
texture, alpha mode (blended glass uses a transparent physical material) and UVs/normals; their
UVs are already normalised 0..1, while panel UVs stay in millimetres and are divided by the panel
tile. Legacy `.fr3d` hardware and cabinet legs keep the neutral hardware finish. Component
textures are embedded in the model file, so no external image path is needed. The GUI viewports
use the same base-colour textures (falling back to the colour factor) instead of drawing the
models in grey.

### Views and the app dialog

The helper accepts:

- `--view yaw,pitch`: any orbit angle in degrees;
- `--front`: a near-orthographic front elevation (12° field of view, straight on);
- `--detail`: a close-up around `--target x,y,z` (project millimetres) with
  `--zoom` (default 2). Without a target it focuses on the right-hand base front;
- `--exposure -5..5`: EV applied to the final picture (0 keeps the neutral render);
- `--white-balance 2000..12000`: colour temperature in kelvin (6500 keeps the neutral render);
- `--safe-frame`: draw the 90 % title-safe frame over the final picture;
- `--orthographic`: use a real orthographic camera instead of the perspective one;
- `--environment path`: an equirectangular PNG/JPEG/WebP or Radiance `.hdr` used as the IBL map;
- `--environment-intensity 0..4`: environment light multiplier (1 keeps the neutral map);
- `--no-shadows` and `--no-ceiling` to turn those off;
- `--ss n` to change supersampling.

The render window’s **Closed + open** option is on by default: it writes `<base>-closed.png` and
`<base>-open.png` (doors and drawers at 0 and 1). Turn it off to write only the single picture saved
in the document.

**File → Export → Render settings…** stores its choices in
`~/.config/cabinetcraft/settings.json` (or `%APPDATA%\cabinetcraft`) as a
`render` object: resolution preset (1600×1000, 2000×1250 or 2400×1500), view
(3/4, front, detail), optional custom yaw/pitch, shadows and ceiling. The Render
buttons read that object, so the next launch keeps the same setup. The helper
defaults to 2400×1500 with shadows and ceiling on.

### Edges and door gaps

The core mesh has hard panel edges; the renderer does not invent bevel geometry
or move the furniture. Crisp edges are read through 3× supersampling, the rim
light and a contact-occlusion pass. The default 2400×1500 output plus the small
AO radius keeps panel joints and the 2 mm door gaps visible at print size.

The 2 mm gap between doors is the project geometry. The renderer does not widen
it or draw a fake black line: changing the gap is a design decision, not a
render setting.

### Known limitations

- three-d 0.19 `PhysicalMaterial` has no clearcoat channel, so lacquered boards
  use low roughness instead of a second specular lobe.
- three-d has no area lights or soft-shadow filtering. The studio uses
  directional and point lights; shadow edges stay fairly crisp. The ceiling is a
  plain slab, not a lamp with a luminous panel.
- The environment is procedural by default; an equirectangular PNG/JPEG/WebP or
  Radiance `.hdr` can replace it (HDR keeps float radiance above 1.0). `.exr` decoding
  and on-demand HDRI download are not enabled yet, and there is no screen-space
  reflection of the product in the floor.
- No normal/bump maps are generated from the albedo; grain is colour only. Component normal
  maps are preserved in the model and in glTF/GLB exports, but the native helper uses their base
  colour and metallic/roughness maps only (no tangent-space normal map yet).
- The AO pass runs on the CPU after the GPU render; it is deterministic and cheap
  at the output resolution but not a physically based GI solution. The door gap
  stays exactly the project's 2 mm; only resolution and AO make it easier to see.
- With the ceiling on, tall rooms get a lower camera so the slab cannot block the
  view. Use `--no-ceiling` (or the dialog switch) to keep a high orbit.

### Scene export (glTF/GLB and OBJ/MTL)

The core exporters live in `crates/dowel/src/scene_export.rs`, `gltf.rs` and `obj.rs`; the CLI (`cabinetcraft gltf|glb|obj`), MCP `export` (`kind: "gltf" | "glb" | "obj"`) and the GUI File → Export menu all call them.

- **Coordinates and units**: the project uses X right, Y up, Z front, millimetres. OBJ keeps millimetres. glTF 2.0 / GLB uses metres (the glTF convention): positions and instance translations are divided by 1000, with the same Y-up rotations.
- **Hierarchy**: a `.cabprj` exports one glTF node per instance with its translation in metres and a quaternion around Y from its rotation; every part is a child node named `<position> <name>` whose `extras.cabinetcraft` carries the instance id, part key, owner, kind and full material name. Walls, floors, the ceiling and generated run parts sit under a `Room` node. A `.cabprt` exports its parts as root nodes. In OBJ, `g instance_<id>_<slug>` groups each instance (its object names are prefixed `<instance name>: `), `g parts` marks a part document and `g room` the room geometry.
- **Material colour**: `Material.color` is authoritative. OBJ/MTL writes `Kd` as the sRGB components 0..1; glTF writes `baseColorFactor` converted from sRGB to linear. The viewport role colour is only the fallback when `color` is unset.
- **Finish**: `gloss` (0–100) maps to glTF `roughnessFactor = 1 - gloss/100` (metallic 0) and to MTL `Pr = 1 - gloss/100`, `Ns = gloss * 9` (0–900). `transparency` maps to glTF `baseColorFactor` alpha + `alphaMode: "BLEND"` and `KHR_materials_transmission` when above 0; in MTL it is `d = 1 - transparency/100`. `grain` and `texture_size` are stored in the glTF material extras and in the OBJ manifest; the panel texture orientation is already baked into the mesh UVs.
- **Textures and UVs**: mesh UVs are millimetres; both exporters write `vt` / `TEXCOORD_0 = uv_mm / texture_size_mm` (default tile 1000 × 1000 mm) with repeat wrapping. OBJ copies existing textures into `textures/` next to the `.obj` and writes relative `map_Kd textures/<file>`; a `<stem>.materials.json` manifest maps full material name → MTL key, colour (hex + linear), texture, tile size, finish, grain and also lists instances and objects. GLB embeds the texture bytes (and `.gltf` embeds the buffer as a base64 data URI), so moving the export folder keeps every reference working.
- **3D components (glTF/GLB)**: placed component models export their own primitives with the source PBR materials (base colour factor/texture, metallic/roughness texture, alpha mode, normal texture) and their 0..1 UVs; `.gltf`/`.glb` embeds the component textures in the buffer. The Blender and Bloodshot sidecars consume that GLB, so the appliances keep their colours and textures without touching the Blender script. Legacy `.fr3d` hardware, cabinet legs and the OBJ/MTL exporter keep the synthetic `hardware` material.
- **Instance survival**: `Job::assembly` keeps the project document alongside the flattened cut/part view, so exports from the CLI, MCP and GUI do not lose instance identity or placement.

## Bloodshot sidecar (still PNG + video MP4)

`crates/dowel/src/blood.rs` is the external path-tracer bridge. It exports the scene with the #7
GLB exporter (textures embedded) into a per-job scratch folder, runs the configured Bloodshot
worker, parses its JSON summary, copies the result to the requested output and removes the scratch
folder on success, failure or cancellation. There is no silent fallback to the three-d helper.

### Configuration

- environment: `CABINETCRAFT_BLOODSHOT` — a worker binary or wrapper script (optional arguments may follow the path in the string);
- `~/.config/cabinetcraft/settings.json` (or `%APPDATA%\cabinetcraft`, `CABINETCRAFT_CONFIG_DIR`): `{"render": {"blood": {"command": "/path/to/blood-worker"}}}` (the flat key `render.blood.command` is also accepted; the GUI Render settings window edits the nested value).
The environment variable wins. Missing configuration fails with an error naming both keys.

### Worker CLI contract

```
<worker> still --scene <file.glb> --out <file.png> --width W --height H --view three_quarter|front [--open] [--samples N]
<worker> video --scene <file.glb> --out <file.mp4> --width W --height H --duration S --fps N --view ... --move orbit|turntable|crane|static [--open] [--samples N]
```

The worker writes the picture/video to `--out` and prints a JSON summary on stdout (the last JSON
object line is used; other log lines may precede it). Recognized fields: `renderer` (default
`"bloodshot"`), `width`, `height`, `duration_ms`. A non-zero exit fails the render and reports
the stderr summary. The worker is never bundled or downloaded by this repository.

### Adapters

- CLI: `cabinetcraft blood <model> -o out.png|out.mp4 [--video] [--width W] [--height H] [--view three_quarter|front] [--open] [--samples N] [--duration S] [--fps N] [--move orbit|turntable|crane|static]`. The video mode is inferred from `.mp4` output or `--video`.
- MCP: `render_blood` (inline PNG or `return: "path"`) and `render_blood_video` (JSON metadata with `path`, `renderer`, `width`, `height`, `duration_ms`, `duration`, `fps`, `move`), both with `source` for a saved file or on the open document.
- GUI: **File → Export → Render with Blood (PNG)…** and **Animar con Blood…** open a dialog (output path, resolution, view, open doors, samples, duration, fps, camera move). The job runs in the background with progress and Cancel; the output path is reported when done.
- Reuse of `.cabredr`: its source, width/height, opening state and camera select the defaults. The worker's two view presets are chosen from the camera (straight-on front within 10° of yaw/pitch 0, otherwise three-quarter); the render document's look preset is not a worker argument (Bloodshot uses its own look).

## Blender Cycles sidecar

`crates/dowel/src/blender.rs` runs the installed Blender in background mode with the embedded
`crates/dowel/assets/blender/render_cabinetcraft.py` scene builder. It reuses the GLB scene export
(#7): material colours, `texture`/`texture_size`, UVs, gloss, transparency and instance transforms
travel inside the GLB, so colours and textures assigned in CabinetCraft arrive in Blender without
duplication.

### Configuration

- Auto-detection: Blender on `PATH`, `/snap/bin/blender`, `/usr/bin/blender`, `/usr/local/bin/blender`,
  the Flatpak export, `/Applications/Blender.app` or `Program Files\Blender Foundation` (Windows).
- `CABINETCRAFT_BLENDER` — Blender executable or command (optional arguments allowed); wins over settings.
- `settings.json` → `render.blender.command` (also edited in **Render settings… → Blender renderer**).
- Blender 4.2 or newer is required; it stays an **optional external process**, not a DLL (GPL boundary;
  no Blender binary is bundled).

### What the script builds

- Imports the GLB and welds box corners, adds 0.8 mm bevelled edges and weighted normals.
- Preserves CabinetCraft colours and textures. Flat untextured materials get a satin Cycles finish
  with fine bump; wood-named untextured materials (roble/oak/nogal/walnut/…) get procedural grain
  tinted from their CabinetCraft colour; assigned image textures are kept as `Base Color`.
- Stages a room around the model: porcelain tiles, plaster walls/baseboards, ceiling with recessed
  fixtures, soft daylight window and warm ceiling spots. For base-cabinet runs it also adds a dark
  stone countertop, glazed subway backsplash, oak board and a celadon bowl with lemons. If the GLB
  already contains a `Room` node, auto staging adds nothing; `--staging auto|room|kitchen|none`
  overrides the choice.
- Cameras: `three_quarter`, `front` and `detail`.
- Cycles on OptiX when available, then CUDA, then CPU; AgX Medium High Contrast; denoise; PNG stills
  and H.264 MP4 orbit videos via Blender's own FFmpeg integration.

### Presets

| Preset | Still | Video (4 s, 24 fps) |
| --- | --- | --- |
| Draft preview | 800 × 500, 32 spp | 640 × 400, 24 spp |
| Final | requested size (1600 × 1000 default), 128 spp | 1280 × 720, 64 spp |

### GUI flow

**File → Export → Render with Blender Cycles…** (also **Render with Blender…** in the Render tab, Render settings and next to **Optimise** in the project Cut tab):

1. Choose Still or Video, view (3/4, front, detail), output path and final resolution/samples.
2. **Preview (draft)** renders in the background and shows the PNG inside the dialog; the three view
   buttons switch between cached previews, and each new view can be previewed separately.
3. **OK — Render final** renders the selected view at final quality and loads it in the same viewer.
4. Video mode renders a short orbit and writes the MP4 plus a poster PNG next to it (`<name>.png`).

### CLI and MCP

```
cabinetcraft blender <model> -o out.png|out.mp4 [--draft] [--video]
    [--width W] [--height H] [--view three_quarter|front|detail] [--samples N]
    [--staging auto|room|kitchen|none] [--open]
    [--duration S] [--fps N] [--move orbit|turntable|crane|static]
```

- `--draft` selects the draft preset (800×500/32 still, 640×400/24 video); explicit flags override.
- MCP: `render_blender` (`preset: "draft" | "final"`, `view`, `width`, `height`, `samples`,
  `staging`) and `render_blender_video` (`duration`, `fps`, `move`). Video metadata includes both the
  MP4 and poster PNG paths.
- `--open` is accepted for contract parity; the Blender worker currently renders closed fronts.

## Phase 1 — Blender sidecar

1. Export the scene as **glTF/GLB** (preferred) or OBJ + MTL (both exporters are implemented; see Scene export above).
2. Write a Blender Python scene from a template:
   - import the file;
   - apply materials from the catalog;
   - add floor, wall, baseboard, lights and cameras;
   - render PNG (and optionally EXR).
3. Return the output paths and the Blender log summary.

The existing prototype in `muebles/render-3d.py` (outside this repository) is a
reference for the scene: catalog textures, studio floor/wall, area lights, three
cameras, Cycles.

### Material catalog

A catalog mapping should be explicit:

```json
{
  "Mallorca": { "catalog": "mallorca", "roughness": 0.5, "texture_size": [600, 800] },
  "White_15": { "catalog": "blanco-nieve", "roughness": 0.42 }
}
```

The catalog is a JSON index of texture files; the textures are not bundled with
CabinetCraft until their redistribution is cleared. The native helper already
reads the per-project texture paths, so an explicit catalog can be added later
without changing the project format.

### Presets

- `studio`: floor + wall + baseboard, soft key/fill/rim, 3/4 camera.
- `front`: orthographic-like front view for documentation.
- `detail`: close-up of a front, slot or hardware.
- `transparent`: transparent background for compositing.

### CLI/MCP shape

```
render { project, preset, camera, width, height, samples, output_dir }
```

`render_photo` is the current MCP tool for the native helper: it takes a path,
`open`, `view`, `width`, `height` and `supersample`, writes the PNG and returns
it. It works on a `.cabprt` or a `.cabprj` (the room is converted to its part
project) and reads the saved file, so the document must be saved first.

The MCP tool returns structured output:

```json
{
  "files": ["render-iso.png", "render-front.png"],
  "preset": "studio",
  "renderer": "blender",
  "duration_ms": 12345
}
```

## Phase 2 — native renderer

A native `wgpu` PBR renderer can reuse the same interface:

- true HDR/EXR environment (the three-d helper already loads an LDR equirectangular map);
- directional/area lights and shadows;
- SSAO, TAA, tone mapping;
- material textures, roughness and metalness (albedo textures already work);
- camera presets.

This is a large project; keep it behind `RenderBackend` so the Blender path
remains available.

## Blender and licensing

Blender is GPL. Calling an installed Blender as a separate process is the
low-risk path. Bundling Blender binaries with a non-GPL product requires legal
review. If the product is open source, bundling is simpler but still needs
attribution and license compliance.

## Testing

- Export test: the generated glTF/OBJ contains all parts and materials.
- Scene test: the Blender script runs with the bundled fixture and produces a non-empty PNG.
- Determinism: geometry/materials are deterministic; the render itself may vary with samples/denoiser.
- Performance: record render time per preset and resolution.

The three-d helper has unit tests for the material palette, texture tile
resolution, texture path resolution, PNG decoding, UV tiling, the fitted camera,
the room-aware camera and ceiling, the detail camera, the studio dome, environment
decoding and cube-map conversion, depth linearization, contact occlusion and the AO
application. It does not need a GPU
or a display for those tests. The GUI tests the render settings defaults and the
dialog-to-helper option mapping.
