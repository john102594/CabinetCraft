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

`apps/render` is a small `dowel-render` binary that loads a `.dcraft`, builds the
same parts as the viewport and renders a studio image with three-d/OpenGL. It is a
separate process, so the design viewport stays on wgpu and the CLI/GUI do not link
a second windowing/OpenGL stack.

- **Framing:** an orbit camera fitted to the actual vertices (not the bounding-box
  corners), so L-shaped kitchens fill the frame. Default 38° yaw, 22° pitch, 35°
  vertical field of view, 5% air around the silhouette.
- **Quality:** PBR (`PhysicalMaterial`), Cook-Torrance GGX, ACES tone mapping,
  sRGB output, 3× supersampling by default (1600×1000). Whites are kept just below
  clipping instead of burning out.
- **Lights:** IBL from a procedural studio environment plus a warm key, a cool
  fill, a rim and two large unattenuated point lights used as softboxes. The key
  light owns a 4096² shadow map.
- **Background:** one seamless cyclorama mesh (wall, quarter-round cove and floor)
  with a baked vertical gradient. Products sit on it and cast a contact shadow
  without a visible wall/floor seam.
- **Window:** a winit 0.28 window with `with_visible(false)` passed to
  `three_d::Window::from_winit_window`, so batch renders do not flash.

```sh
cargo build -p dowel-render
cargo run -p dowel-craft -- render project.dcraft -o project.png \
  [--width 1600] [--height 1000] [--view yaw,pitch] [--ss 3] [--no-shadows]
```

The GUI has the same action in **File → Export → Render image (PNG) beside the
project**: it saves pending edits, writes `<project>.png` next to the `.dcraft`
and reports the path in the status bar.

Both adapters look for the helper next to the running binary; `DOWEL_RENDER`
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

### Edges and occlusion

The core mesh has hard panel edges; the renderer does not invent bevel geometry.
Crisp edges are read through 3× supersampling, the rim light and a contact
occlusion pass. After the render, the depth buffer is used to compute a small
screen-space ambient occlusion (panel joints, recesses and floor contact), which
is multiplied into the image before it is saved. It is a contact/AO aid, not a
full SSAO or ray-traced solution.

### Known limitations

- three-d 0.19 `PhysicalMaterial` has no clearcoat channel, so lacquered boards
  use low roughness instead of a second specular lobe.
- three-d has no area lights or soft-shadow filtering. The studio uses
  directional and point lights; shadow edges stay fairly crisp.
- The environment is procedural (a graded dome with two softboxes), not an HDRI,
  and there is no screen-space reflection of the product in the floor.
- No normal/bump maps are generated from the albedo; grain is colour only.
- The AO pass runs on the CPU after the GPU render; it is deterministic and cheap
  at the output resolution but not a physically based GI solution.

## Phase 1 — Blender sidecar

1. Export the scene as **glTF/GLB** (preferred) or OBJ + MTL.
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

- IBL/HDRI environment (the three-d helper already does a procedural version);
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
the studio dome, depth linearization, contact occlusion and the AO application.
It does not need a GPU or a display for those tests.
