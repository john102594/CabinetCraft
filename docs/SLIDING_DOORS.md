# Sliding doors — domain spec

## Scope of the first implementation

- Straight wardrobe/opening, not corner units.
- Two or three tracks, two to eight leaves.
- Top track, bottom guide, rollers, anti-jump and floor guide as hardware models.
- Manual hardware selection from a catalog; no automatic purchase optimization yet.

## Coordinates

Same as the core: **X** right, **Y** up, **Z** toward the front. All dimensions in millimetres.

## Inputs

| Parameter | Meaning |
|---|---|
| `opening_w`, `opening_h` | Clear opening of the carcass |
| `leaf_t` | Leaf thickness (18/20 mm typical) |
| `material` | Leaf material and edge banding |
| `n` | Number of leaves (2 for MVP) |
| `overlap` | Overlap between adjacent leaves (40–60 mm typical, minimum 20) |
| `tracks` | 2 or 3 |
| `top_track_h` | Top track height (40 mm typical) |
| `bottom_guide_h` | Bottom guide height (20 mm typical) |
| `top_clearance` | Clearance above the leaf (10–20 mm) |
| `bottom_clearance` | Clearance below the leaf (10–20 mm) |
| `side_clearance` | Track overhang beyond the opening (5–10 mm) |
| `hardware_kit` | Roller/guide kit id |

## Geometry

```
leaf_w = (opening_w + (n - 1) * overlap) / n
leaf_h = opening_h - top_track_h - bottom_guide_h - top_clearance - bottom_clearance
x_i    = i * (leaf_w - overlap)          // i = 0..n-1
track_len = opening_w + 2 * side_clearance
```

Front/back assignment:

- 2 tracks: even leaves on the front track, odd leaves on the back track.
- 3 tracks: cycle front / middle / back; the middle track needs its own Z offset.

Z positions are derived from the carcass front, the track profile depth and the leaf thickness. The two leaves must never intersect in Z.

## Validation

Return codes and human messages:

- `leaf-too-wide` — leaf exceeds the panel or hardware limit.
- `leaf-too-heavy` — leaf mass above the roller capacity.
- `leaf-too-tall` — above the track/roller limit.
- `overlap-too-small` — below the minimum.
- `clearance-too-small` — top/bottom clearance below the hardware requirement.
- `track-too-short` — track shorter than the opening plus overhang.
- `opening-invalid` — zero/negative dimensions.
- `mounting-conflict` — the track or leaf collides with the carcass, top panel or adjacent product.

Mass estimate: `leaf_w * leaf_h * leaf_t * density` with a configurable density (default 730 kg/m³ for chipboard/MDF). Warn, do not silently clamp.

## Outputs

- Leaves as `Part`s with material, edge banding and grain.
- Top track and bottom guide as parts or linear items; holes/drilling for the selected kit.
- Hardware rows: rollers, anti-jump, floor guide, stoppers, screws.
- Validation issues.
- Optional animation metadata for the Blender sidecar (leaf travel, open/closed positions).

## Commands

```
sliding_door.add { at: [x, y] in the front view | position, opening_w, opening_h,
                   material, n (2…8), overlap, tracks (2 | 3), top_track_h,
                   bottom_guide_h, top_clearance, bottom_clearance,
                   side_clearance, edge, hardware_kit }
sliding_door.set { id, ...fields }
sliding_door.remove { id }
sliding_door.validate { id | ...fields }
```

`at` takes the nearest opening on the front view (the GUI "Corrediza" door type); `cabinet` may be
given instead of `at`, `position`, `opening_w` and `opening_h`. The leaf thickness comes from
`material`. The GUI door tool places a two-leaf, two-track system with a 50 mm overlap.

The MCP tools mirror these commands; see `docs/MCP.md`.

## Tests

- Two leaves, 1800 mm opening, 50 mm overlap: each leaf 925 mm; last leaf ends at 1800 mm.
- Zero/negative opening is rejected.
- Overlap below the minimum is rejected.
- Leaf height includes top/bottom track and clearances.
- Front and back leaves do not intersect in Z.
- Heavy/tall leaf produces a warning, not a silent success.
- A fixture wardrobe round-trips through `.dcraft`.

## Open questions

- Are track profiles stock parts, aluminum extrusions or user-defined profiles?
- Does the hardware kit define drilling, or do we need a separate drilling rule per roller?
- How do corner wardrobes split the opening between two sliding systems?
- Do we animate leaves in the native viewport, or only in Blender initially?
