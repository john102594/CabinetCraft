# Backlog

Priority: **P0** blocks the first milestone, **P1** next, **P2** later.

## Milestone M1 — CabinetCraft baseline + sliding door MVP

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| CC-001 | Rename workspace packages, binaries, UI title and MCP server to CabinetCraft | P0 | done | `cabinetcraft-core`, `cabinetcraft-cli`, `cabinetcraft-mcp`, `cabinetcraft`, `cabinetcraft-console`, `cabinetcraft-render`; config folder `~/.config/cabinetcraft` migrates from `dowel-craft` |
| CC-002 | Adapt CI, release workflows and packaging to the new names | P0 | done | Workflows, WiX installer, macOS bundle and Homebrew scripts use the `cabinetcraft` binaries and assets |
| CC-003 | Add a fixture wardrobe and a golden test for the current output | P0 | todo | Use a small 2-door project |
| SD-001 | Sliding door domain and commands | P0 | todo | `sliding_door.add/set/remove/validate` |
| SD-002 | Two-track layout with overlap and clearances | P0 | todo | 2 leaves, 50 mm overlap, top/bottom clearances |
| SD-003 | Generate leaves, tracks, rollers and guides | P0 | todo | Tracks as parts/linear items; hardware BOM |
| SD-004 | Sliding door validation and tests | P0 | todo | Weight, deflection, clearance, impossible geometry |
| RD-001 | glTF/OBJ export for the render sidecar | P1 | done | `scene_export.rs` + `gltf.rs` (GLB/gltf, PBR materials, embedded/copied textures, instance hierarchy, room) and `obj.rs` (Material.color, finish, instance groups, relative textures + manifest); CLI `gltf`/`glb`/`obj`, MCP `export`, GUI Export menu; Blender sidecar remains RD-002 |
| RD-002 | Blender headless render command and studio preset | P1 | done | `blender.rs` + embedded `assets/blender/render_cabinetcraft.py`: exports GLB, runs the installed Blender headless with Cycles (OptiX/CUDA/CPU), bevels, CabinetCraft colours/textures, staged room, AgX; CLI `blender`, MCP `render_blender`/`render_blender_video`, GUI dialog with draft preview, cached multiple views, final render and orbit MP4; auto-detects Blender or reads `CABINETCRAFT_BLENDER` / `render.blender.command` |
| RD-006 | Bloodshot render sidecar (still PNG + video MP4) | P1 | done | `blood.rs`: exports GLB (#7), runs the external Bloodshot worker (`CABINETCRAFT_BLOODSHOT` or `render.blood.command` in settings.json), parses its JSON summary, copies the PNG/MP4 and cleans scratch; MCP `render_blood`/`render_blood_video`, CLI `blood`, GUI dialog with background/cancel; `.cabredr` supplies size, camera view and opening; worker stays in the Bloodshot repo |
| MCP-001 | High-level MCP tools for cabinet and sliding doors | P1 | todo | See `docs/MCP.md` |
| MCP-002 | MCP integration tests | P1 | todo | One fixture per tool |

## Libraries — boards and edge bandings

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| LIB-001 | Core library storage and commands | P1 | ongoing | `design::catalog` with `materials.json`/`edges.json`; `material.*`/`edge.*` library, `use`, `push`, `status`; library writes are global, not undo steps |
| LIB-002 | Library windows | P1 | ongoing | Polyboard-style table (Material, Description, Thickness, Grain, Price, Colour, Transparency, Gloss, Texture), form with Advanced fields, New/Duplicate/Delete/Save, OK/Cancel |
| LIB-003 | Library-first material and edge pickers | P1 | ongoing | Project entries first, then the library; a library-only entry is copied into the project on choice (`material.use`, `edge.use`) |
| LIB-004 | Project panel library flow | P1 | todo | Save to library, Update from library, "library copy differs" badge; seed a new project from the library |
| LIB-005 | Document the libraries | P1 | done | `docs/LIBRARIES.md`, `docs/MCP.md`, architecture, help (EN/RU), Russian UI strings |
| MET-001 | Sub-methods and their assembly editor | P2 | todo | "Sub-methods ▸" stays a disabled placeholder until the editor exists |
| MET-002 | Methods bound to materials | P2 | todo | A board names the manufacturing method; cabinets built from it use that method |

## Documents, workspaces and the part library

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| DOC-002 | Rename part documents to `.cabprt` | P0 | ongoing | Core extension constant and `is_part_file`; GUI opens and saves `.cabprt`; CLI, MCP and docs use `.cabprt` and still read legacy `.dcraft` |
| DOC-003 | Project document `.cabprj` | P0 | ongoing | Core: name/client/notes, instances with embedded snapshots, overrides, room surfaces, source sync, overlaps; GUI project window, MCP `assembly_*` and CLI project commands |
| DOC-004 | GUI project pane | P0 | ongoing | `apps/gui/src/project.rs` is wired: Instances, Room, Cut, Budget and Library tabs; UI tests and polish pending |
| DOC-005 | Drawing document `.cabdraw` | P1 | ongoing | Core done: `drawing_doc.rs` sheets, views, dimensions, notes and title block, SVG/HTML output; CLI `drawing`, MCP `drawing_*` and a GUI sheet editor with preview |
| DOC-006 | Render document `.cabredr` | P2 | ongoing | Core done: `render_doc.rs` camera, lights, material overrides, size/preset and validation; CLI `renderdoc` and MCP `renderdoc_*`; GUI pane with PNG preview; parts and projects render through a temporary free-panel project |
| DOC-007 | Drawing and render document tests | P1 | ongoing | `crates/dowel/tests/drawing_render.rs`: SVG/HTML output, save/load round trips, foreign format tags and a project source; CLI/MCP/UI adapter tests pending |
| DOC-008 | Render backend from `.cabredr` settings | P2 | todo | Part and project PNG render works; presets, background and light/material overrides still need native-backend support |
| LIB-006 | Part library index | P1 | ongoing | `partlib.rs`: `library.sqlite` in the config dir, reindex, roots and facets; metadata lives in the part; save to library, root manager, thumbnails and index-on-save in the GUI; MCP `library_*`, a Library tab and CLI `library` commands |
| CUT-001 | Cut workspace | P1 | ongoing | `cut.rs`: consolidated list, runs with params/groups/layout, selected run, refresh; MCP `cut_*`, a Cut tab and CLI project commands |
| CUT-002 | Cutting optimizer engine | P1 | done | `nest_opt.rs` nests with the vendored `guillotine` optimizer (`vendor/cutopt/guillotine`): default engine, greedy fallback, deterministic; `engine` in `cut.run`, the CLI `--engine`, MCP `cut`/`cut_run`/`export` and the Cut tabs; a run records the engine of every board |
| BUD-001 | Budget workspace | P1 | ongoing | `budget.rs`: boards m², edge m, hardware pcs and cutting sheets; prices keyed `board:`, `edge:`, `hardware:`, `cut:`; MCP `budget`, a Budget tab and CLI project commands |

## Milestone M2 — Kitchen hardware + assemblies

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| HW-001 | Hardware catalog: hinges, runners, lift systems, handles | P1 | done | `design/hardware_catalog.rs` with `hardware.json`, editable in Libraries > Hardware; `.fr3d` models still load |
| HW-002 | Drilling rules and BOM for kitchen hardware | P1 | done | Hinge cup/plate, runner screws and handle holes from the catalogue; cabinets add hinges and runner pairs to the BOM |
| AS-001 | Assembly and product instances | P1 | ongoing | `.cabprj` with embedded snapshots, overrides, transforms and source sync; GUI project window, MCP `assembly_*` and CLI project commands |
| AS-002 | Collision checks and validation | P1 | done | Axis-aligned overlaps plus door-swing and drawer-pull clearance in `project.validate`; shown by Check clearances in the project window |
| AS-003 | Assembly cut list and render | P1 | ongoing | Consolidated cut list, estimate and project PNG render; exporting the selected run as a document is pending |
| SD-005 | Three-track and corner sliding systems | P2 | todo | After the two-track MVP |
| HW-003 | Appliance/filler/countertop rules | P2 | todo | Kitchen runs |

## Milestone M3 — Rendering and productization

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| RD-003 | Material catalog and texture pipeline | P1 | todo | Catalog JSON + PBR parameters; licensing review |
| RD-004 | Native `wgpu` PBR viewport | P2 | todo | IBL, shadows, SSAO, TAA; same render interface |
| RD-005 | Render presets and batch rendering | P1 | todo | Studio, wall/floor, transparent, detail |
| UI-001 | UI polish and onboarding | P2 | todo | Keep egui or evaluate a new shell |
| UI-002 | Theme configurator and VS Code themes | P1 | done | Runtime palette, built-in dark/light, colour editor, viewport/grid tokens and JSON/JSONC/VSIX import; see `docs/THEMES.md` |
| PKG-001 | Linux packaging (deb/AppImage/Flatpak) | P2 | todo | Windows/macOS later |
| DOC-001 | User guide, examples and video scripts | P1 | ongoing | Every feature gets a short guide |

## Non-goals for now

- Cloud sync, multi-user editing and a hosted service.
- Full CAM postprocessor library.
- Mobile UI.
- Replacing BAZIS import/export.
- Redistributing third-party catalogue textures without permission.

## First iteration plan

1. Run `cargo check --workspace` and fix the GUI system dependencies.
2. Rename the project and binary; keep upstream compatibility.
3. Add `sliding.rs` types and `sliding_door.add` with a two-leaf layout.
4. Add a fixture wardrobe and tests.
5. Export the parts and a Blender render.
6. Wire the MCP tool.

## UI feedback pass (2026-12-06)

| ID | Item | Status | Notes |
|---|---|---|---|
| UI-003 | Wizard: door type | done | None/Hinged/Sliding; sliding through `cabinet.add` in GUI, CLI and MCP |
| UI-004 | Wizard: door/drawer steppers | done | Limits 0–4, 0–6, leaves 2–3 |
| UI-005 | Documents as tabs | done | Project/drawing/render tabs, dirty close prompts, quit coverage |
| UI-006 | Assembly drag in 3D | done | Floor-plane drag, 10 mm toggle, one undo step |
| UI-007 | No whole cabinets in a part | done | Insert has six geometry entries; second cabinet refused |
| UI-008 | Drawing zoom/pan | done | Wheel, middle/Space+drag, Fit, double-click |
| UI-009 | Quick dimensions | done | Aligned/horizontal/vertical, box-level snapping and highlight |
| UI-010 | Render camera by hand | done | Interactive 3D preview written to `.cabredr` |
| UI-011 | Render openings | done | Door/drawer opening in document, preview and PNG |


## Documento imprimible y accesibilidad — pendientes (2026-12-08)

El documento PDF nativo ya imprime portada con cliente, vistas, frente acotado, corte con detalle de gola, despiece ilustrado y lista de cortes (crates/dowel/src/document.rs; CLI document; MCP document_pdf; entrada en Exportar de la GUI). Queda por delante:

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| DOC-010 | Diálogo del documento en la GUI | P1 | todo | Ventana con cliente (precargado del proyecto), formato de hoja y casillas de portada, vistas y planos; el plano de corte va siempre. Hoy la entrada de Exportar usa el cliente del proyecto y todas las secciones. |
| DOC-011 | Formato de hoja nativo | P1 | todo | pdf.rs ya pagina con el tamaño que declara cada SVG, pero portada y vistas están fijas en A4 y el plano de corte sale siempre A4. Falta un enum Sheet (A4, A3, A2, A5, Carta, Oficio) en document::Options y aplicarlo; decidir si los planos de corte se escalan o se avisa que van en A4. |
| DOC-012 | Tabla de posiciones en el frente acotado | P2 | todo | El PDF hecho a mano tenía una tabla con x/y/z de las piezas principales y se perdió al portarlo: ahora solo hay cadenas de cotas. Reconstruirla por grupos (cuerpo, frentes y gola, caja de cada cajón). |
| DOC-013 | Canto propio de las puertas | P2 | todo | Cabinet tiene un solo canto para cuerpo y puertas, y las piezas que genera no admiten edición individual: panel.edge solo acepta Object::Panel y el editor de canteado de la GUI solo aparece para paneles sueltos, así que las puertas hoy solo heredan el canto del mueble. Agregar door_edge opcional a Cabinet y usarlo en las hojas de puerta; si está vacío, cae al canto del mueble. |
| MOD-001 | Edición por pieza sobre partes generadas | P2 | todo | Las piezas de un gabinete se regeneran desde los parámetros (design::build llama a cabinet() en cada pasada): cualquier edición individual de una pieza generada se pierde, y hoy ni siquiera se puede aplicar porque panel.edge/panel.groove/panel.cutout solo aceptan Object::Panel. El patrón de override ya existe para frentes (Cabinet::fronts: Vec<FrontOverride>, tamaño y desplazamiento por índice en la lista generada). Falta generalizarlo a una capa de overrides por identidad de pieza generada (lado, piso, techo, estante, puerta, frente de cajón) para canto, material, contorno y mecanizados, aplicada al final de cabinet(). DOC-013 es un subconjunto: si MOD-001 entra, se resuelve dentro. |
| A11Y-001 | Accesibilidad de menús y paleta | P1 | todo | Los botones de la barra superior ya tienen nombre (commit eb9b2d7) y el MCP puede abrirlos. Falta verificar los ítems de los menús desplegables y nombrar los botones de icono de la paleta, la barra de vistas y la estructura del modelo, para que un agente de escritorio opere sin coordenadas. |

Orden sugerido: DOC-011, después DOC-010 (el diálogo expone el formato), y en paralelo A11Y-001 (verificar menús con un snapshot y nombrar lo que falte). MOD-001 es la mejora de fondo y absorbe a DOC-013; DOC-012 queda independiente.

Criterio de aceptación para cada una: la suite del workspace sigue verde, el comportamiento nuevo tiene test (unitario donde se pueda y manual con captura donde toque GUI) y la documentación de usuario (docs/DOCUMENTS.md o docs/MCP.md) queda al día.


## El mueble es el contenedor (2026-12-09)

Un mueble es **una sola cosa**: todo lo que se agrega en modo mueble (puerta, panel, gaveta, estante, división, montante) tiene que colgar de ese mueble en la Estructura del modelo. Hoy las herramientas de la paleta crean piezas "libres" que van a un bloque aparte (o a la raíz) y aparecen como ítem independiente. El bloque de piezas libres queda solo para documentos sin mueble.

| ID | Feature | Priority | Status | Notes |
|---|---|---|---|---|
| STR-001 | Todo lo agregado en modo mueble cuelga del mueble | P1 | done | El gabinete gana su propia lista de piezas (plano, tamaño, material, cantos, ranuras, posición relativa al mueble). panel.add y las herramientas de la paleta apuntan al mueble activo (o al que está bajo el clic) y design::build las emite con owner = id del gabinete, así el árbol las muestra adentro. El estante/división/frentes paramétricos ya cuelgan del mueble; esto cubre las piezas dibujadas a mano. Sin bloque de libres cuando hay mueble. |
| STR-002 | Mover el mueble mueve sus piezas | P2 | done | Las piezas se guardan relativas al origen del gabinete, para que mover el mueble las arrastre. |

Hecho en la rama feat/cabinet-container (4fea3c3): Cabinet.parts; panel.add, door.add y drawers.add aceptan cabinet; build las emite con owner del mueble y su posición; las herramientas "en un hueco" pasan el mueble bajo el clic; posición mundial a la entrada, guardada relativa al mueble (mover el mueble las mueve). Pruebas: panel y puerta agregados a un mueble quedan con owner del mueble y dentro de su caja; suite del workspace 20/20.
