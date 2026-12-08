# Configurable hardware catalog

Branch: `feat/template-library-hardware`. Test runner: `cargo test -p cabinetcraft-core` plus `cargo check --workspace`.
Delivery: work-unit commits on the feature branch; push and PR stay with the user.

## Specs

S1. Editable hardware catalog. A global `hardware.json` in the config directory holds entries with
name, kind (hinge, runner, handle), article, unit and price, plus the drilling parameters of the kind.
`hardware.library`, `hardware.library_add`, `hardware.library_set`, `hardware.library_remove`,
`hardware.use`, `hardware.push` and `hardware.status` mirror the material and edge commands.

S2. Drilling rules from the catalog. Hinges drill the cup and the plate holes with the catalog
diameter, depth, setback, offset and spacing. Runners drill their screws at the catalog offsets and
diameter. Handles drill their holes with the catalog diameter, depth and spacing. Built-in entries
reproduce today's dimensions, so existing parts do not change and old files keep working.

S3. BOM and estimate use the catalog. Hardware rows carry the catalog article and price; the budget
falls back to the catalog price when there is no manual override. Names are matched exactly, then by
the longest catalog name that prefixes the generated name (e.g. "Ball-bearing runner 500 mm").

S4. Reproducible parts. A part embeds the hardware copies it uses (`hardware: []` in `.cabprt`), like
materials and methods, so a file opens the same on another machine. `cabinet.add/set` accept `hinge`,
`runner` and `handle_hardware` names.

S5. Parametric cabinets get hinges and runners. Door leaves get the hinge count by height on the
side that has a carcass member (side panel or partition); drawer boxes get a runner pair. They appear
in the 3D model, in the BOM and in the analysis.

S6. Interface. Libraries > "Hardware…" opens a catalog window (list, new, duplicate, delete, save) and
the cabinet editor offers Hinge, Runner and Handle pickers from the project and the library.

## Tasks

| ID | Spec | Route | Status |
|---|---|---|---|
| T1 | Core module, built-ins, library file and commands | inline | done |
| T2 | Project copies, cabinet fields, validation | inline | done |
| T3 | Hinges and runners in the cabinet build | inline | done |
| T4 | BOM, budget article and price | inline | done |
| T5 | Hardware window and cabinet pickers | inline | done |
| T6 | Tests, docs, translations, commit | inline | done |

## Log

Evidence: `cargo test -p cabinetcraft-core` 181 + 9 + 21 + 1 + 1 + 7 pass;
`cargo check --workspace` clean. Built-ins reproduce the old hinge, runner and handle dimensions.
The cabinet adds hinges to door leaves and a runner pair to drawer boxes; both reach the BOM.
L1 (2026-12-08, verbatim): "Dale implementa la 1 y 2 ojo que hay otra sesión corriendo unas mejoras
que no afecten no se si lo trabajas en un nuevo worktree y cuando lo termines recuerda arrancar con la
tercera feature"

Approved scope, from the assistant's previous message, item 2:
- Catálogo de herrajes configurable + reglas de perforación y BOM (HW-001/002). Hoy hay bisagras,
  correderas y manijas modeladas internamente, pero no un catálogo editable por proveedor con precios
  y brocas. Es el salto de "dibuja muebles" a "fabrica muebles".
