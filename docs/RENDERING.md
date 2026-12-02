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

## Phase 1 — Blender sidecar

1. Export the scene as **glTF/GLB** (preferred) or OBJ + MTL.
2. Write a Blender Python scene from a template:
   - import the file;
   - apply materials from the catalog;
   - add floor, wall, baseboard, lights and cameras;
   - render PNG (and optionally EXR).
3. Return the output paths and the Blender log summary.

The existing prototype in `muebles/render-3d.py` (outside this repository) is a reference for the scene: catalog textures, studio floor/wall, area lights, three cameras, Cycles.

### Materials

A material mapping should be explicit:

```json
{
  "Mallorca": { "catalog": "mallorca", "roughness": 0.5, "texture_size": [600, 800] },
  "White_15": { "catalog": "blanco-nieve", "roughness": 0.42 }
}
```

The catalog is a JSON index of texture files; the textures are not bundled with CabinetCraft until their redistribution is cleared.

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

- IBL/HDRI environment;
- directional/area lights and shadows;
- SSAO, TAA, tone mapping;
- material textures and roughness/metalness;
- camera presets.

This is a large project; keep it behind `RenderBackend` so the Blender path remains available.

## Blender and licensing

Blender is GPL. Calling an installed Blender as a separate process is the low-risk path. Bundling Blender binaries with a non-GPL product requires legal review. If the product is open source, bundling is simpler but still needs attribution and license compliance.

## Testing

- Export test: the generated glTF/OBJ contains all parts and materials.
- Scene test: the Blender script runs with the bundled fixture and produces a non-empty PNG.
- Determinism: geometry/materials are deterministic; the render itself may vary with samples/denoiser.
- Performance: record render time per preset and resolution.
