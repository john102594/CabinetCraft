# Libraries — boards and edge bandings

## The problem

Materials and edge banding used to live only inside a project. Every new furniture project started empty, so the
same board was typed again — thickness, sheet size, price, texture — and two spellings of the same name became two
different materials. Nothing could be shared between projects or kept as a house standard.

## The model

Three layers, the same pattern as manufacturing methods:

1. **Global library.** The board materials and edge bandings of this computer, in the config directory. It is not
   part of any project and is not copied into a `.dcraft`.
2. **Project copies.** Every project keeps its own `materials` and `edges` lists — the entries it actually uses.
   They are saved in the `.dcraft`, so the file opens the same on a machine without the library.
3. **References by name.** Cabinets, doors, countertops, free panels and their edge banding store the name; the
   builder looks the name up in the project's own list.

The library is a source of entries, not a dependency of the model. Building, cutting, the estimate and the
renderers always read the project copies.

**Invariant:** editing the library never changes a project. Adding, changing or removing a library entry only
changes the files in the config directory; an open project keeps the copies it has until the user imports the
entry again (`material.use`, `edge.use`). A copy that differs from the library is reported by
`material.status` / `edge.status` and shown in the project panel as a "library copy differs" badge.

## Files

| File | Contents |
|---|---|
| `materials.json` | `{"materials": [...]}` — board materials |
| `edges.json` | `{"edges": [...]}` — edge bandings |

The folder is resolved in this order:

1. `CABINETCRAFT_CONFIG_DIR` — used as the folder itself (tests and portable installs);
2. `$XDG_CONFIG_HOME/cabinetcraft`;
3. `%APPDATA%\cabinetcraft` on Windows;
4. `~/.config/cabinetcraft` otherwise.

The former `dowel-craft` folder (and the older `basis-craft`) is moved to `cabinetcraft` on first use, so
libraries, settings and recent files carry over; if the move fails, the known files are copied.

A missing or unreadable file is an empty library, not an error. Writing creates the folder and rewrites the whole
file.

The entries are the same objects as in a project, so the two never diverge in meaning:

```json
{
  "materials": [
    {
      "name": "Roble 19",
      "thickness": 19,
      "sheet": [2800, 2070],
      "price": 28.5,
      "description": "oak veneer, matt",
      "grain": true,
      "color": [200, 170, 120],
      "transparency": 0,
      "gloss": 30
    }
  ]
}
```

```json
{
  "edges": [
    { "name": "PVC 2", "thickness": 2.0, "width": 19.0, "price": 0.9, "color": [210, 180, 140] }
  ]
}
```

Board fields: `name`, `thickness`, `article`, `sheet` `[length, width]`, `coef`, `trim`, `kerf`,
`texture`, `texture_size` `[along, across]`, `price`, `price_per_sheet`, `weight`, and the library fields
`description`, `grain`, `color` `[r, g, b]`, `transparency` (0–100 %), `gloss` (0–100 %).

Edge fields: `name`, `thickness`, `article`, `width`, `price` per metre, `description`, `texture`,
`color`, `transparency`, `gloss`.

New fields are `serde(default)`: an older file without them loads unchanged, and a field left out of the JSON
falls back to its default. The project format stays `"dowel-craft/2"`.

## Commands

`material.*` works on boards, `edge.*` on edge bandings; the parameters are identical.

| Command | Parameters | Result |
|---|---|---|
| `material.library` / `edge.library` | — | the whole library, `{"materials": [...]}` / `{"edges": [...]}` |
| `material.library_add` / `edge.library_add` | a full entry, the same fields as in the project | adds it or replaces the entry with that name; returns the updated library |
| `material.library_set` / `edge.library_set` | `{name, ...fields}` | patches the entry by name and returns the updated library (adds it if missing, like `library_add`) |
| `material.library_remove` / `edge.library_remove` | `{name}` | deletes it from the library; returns the updated library |
| `material.use` / `edge.use` | `{name}` | copies the library entry into the project, adding or replacing the project copy by name; a normal, undoable project edit |
| `material.push` / `edge.push` | `{name}` | copies the project entry into the library, replacing a same-name entry; a library write, not an undo step |
| `material.status` / `edge.status` | — | one row per project entry: `{"name": "...", "current": true}` |

`library_add` and `library_set` are both upserts; the library has no separate "create" and "rename". Entries
match by name. `current: false` means the project copy differs from the library entry, or the library has no
entry with that name.

Example — save a project board to the library:

```json
{ "command": "material.push", "params": { "name": "Roble 19" } }
```

Example — put a library board into the project (the pickers do this automatically):

```json
{ "command": "material.use", "params": { "name": "Roble 19" } }
```

Example — change the price in the library only:

```json
{ "command": "material.library_set", "params": { "name": "Roble 19", "price": 31.0 } }
```

### Rules

- **Library writes are global.** `*.library_add`, `*.library_set`, `*.library_remove` and `*.push` write the
  files in the config directory immediately. They are not project edits, create no undo step, and Ctrl+Z in a
  project does not revert them.
- **`*.use` is a project edit.** It copies the entry into the project and is undone like any other change. The
  copy then diverges freely: editing the project material does not touch the library.
- **Removing is permanent.** There is no trash and no undo for `*.library_remove`; a caller (the GUI or an MCP
  client) must ask the user before removing an entry. Projects keep their copies either way.
- **Same name, one entry.** `*.push` and `*.library_add` overwrite a library entry with the same name; there is
  no automatic "board (2)".

## GUI flow

The **Libraries** menu is the first menu:

- **Material - boards…** and **Material - edge bandings…** open the two Polyboard-style tables: Material,
  Description, Thickness, Grain, Price, Colour, Transparency, Gloss, Texture. Below the table is the form for the
  selected entry, with its Advanced fields, and the New, Duplicate, Delete and Save buttons; OK and Cancel close
  the window.
- **Manufacturing methods…** opens the neighbouring global library of cabinet-building rules. The window's
  **Default for new cabinets** selector marks the method new cabinets, wall units and corner units use when
  no other is chosen; without a mark a method named “Standard”/“Estándar” is the default. The method is
  copied into the project as usual, so the file opens the same elsewhere. When **Save library** changes
  a method that furniture of the open project applies, a dialog lists the cabinets and corner units and
  asks whether to update them to the new rules: accepting replaces the project's copy (`method.apply`)
  and moves the gola flag with the method; declining keeps the old copy.
- **Profiles…** opens the global profile library: **New profile…** draws a closed cross-section from scratch (name, thickness, optional material) with a 3D extruded preview and saves it to profiles.json; free panels can still be saved from Properties → Panel → **Save as profile…**.
- Sub-methods are not shown in the menu yet: they stay in the backlog until the assembly editor exists.

Saving in a library window writes the library file. New, Duplicate and Delete operate on the library only; a
project is never part of the transaction.

A material or edge picker lists the project's entries first, then a **Library** section with the entries the
project does not have. Choosing a library entry imports it on the spot (`material.use`, `edge.use`), so the
form can be filled in and the part created without a separate trip to the library window.

In the project panel, each material and edge card has **Save to library** (`*.push`), **Update from library**
(`*.use` again) and, when the project copy differs, a **library copy differs** badge. New projects can start
seeded from the library, so the first cabinet does not begin with an empty material list.

## 3D components

**Libraries > 3D components…** edits the global component library for appliances and other 3D models:
GLB, self-contained glTF and OBJ files are imported with **Import 3D model…**, copied to
~/.config/cabinetcraft/components/ and listed in components.json with their category and bounding box in
millimetres. **Import examples** loads the CC0 samples under examples/appliances (refrigerator, microwave,
oven, dishwasher). **Place in document** adds the selected component to the open part (as a furniture object) or
project (as a placed room instance); components are drawn in 3D and renders and appear in the estimate, but never
in the cut list. Formats such as 3DS or FBX are converted to GLB first (for example with Blender).

## Hardware

Hinges, drawer runners and handles follow the same pattern in `hardware.json`: the catalogue is global to
the machine, every project keeps the copies it uses, and a cabinet names the entry. **Libraries > Hardware…**
edits the catalogue; each kind carries its drilling fields and the price used by the budget. See
`docs/DOCUMENTS.md` for the fields and the BOM rules. The three libraries are separate files:
`materials.json`, `edges.json` and `hardware.json`.

## Migrating existing projects

Older projects contain only their own copies and no library entries. To reuse their boards:

1. Open the project.
2. Use **Save to library** on each material and edge banding, or call `material.push` / `edge.push` with the
   name for each entry.
3. The project file does not change; the entries become available to new projects and to the pickers.

There is no bulk "push all" command: `project.get` returns the project, and a script loops over its `materials`
and `edges` and calls `*.push` for each. If two projects carry the same board name with different prices or
textures, the last push wins — check the library table before saving over an entry.

## Still planned

- Sub-methods and their assembly editor.
- Methods bound to materials: a board names the manufacturing method used to build cabinets from it.
- Colour, transparency and gloss used by the renderers. The 3D renderer still guesses colours from material
  names; the library fields are stored and shown but not rendered yet.
