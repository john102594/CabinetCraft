# Cocina 2230 con cajones por espacio

Branch: main checkout (no branch yet). Delivery: work-unit commits on a feature branch; push and PR stay with the user.
Runner: `cargo test --workspace`; `cargo check -p cabinetcraft`.

## Specs

S1. Drawers belong to a **space**, not to the whole cabinet. A space runs from the carcass floor or
from the top face of a shelf up to the next shelf of its section (or the top panel); each space has its
own section and its own list of front heights, bottom to top. Existing files with `drawers` keep
working: an empty `drawer_spaces` means one stack at the bottom of `drawer_section`.
User, verbatim (2026-12-08): "Arregla eso de los cajones debe permitir agregar cajones or espacios no a
miebles xq si quiero hacer un mueble mitad cajones no me dejaría".

S2. Module B (template): cabinet 430 x 800 x 550, white 18 body, three drawers in two spaces:
lower space (floor 0) with fronts 250 + 250 and a 25 mm gola gap shared between them; upper space
(above a shelf at 536, floor 554) with one 150 front and the gola above it, under the top panel.
Two golas in total. Front material: taupe 18, like module A.

S3. Module B is saved as a template in `out/plantillas/` and indexed by the part library.

S4. Project "Cocina John", client John; insert 3 x module A (600) + 1 x module B (430), all on the
same front line (same Y and Z, X in sequence).

S5. Check clashes in the project; render the closed and the open pair from the software.

S6. Deliver an HTML step by step with the F12 captures and the renders, in the style of
`out/gabinete-cocina-600.html`.

S7. Everything on the desktop side goes through agent-desktop only: accessibility clicks, keys and F12
captures. No CLI and no CabinetCraft MCP for creating or changing furniture.

## Tasks

| ID | Spec | Route | Status |
|---|---|---|---|
| T1 | Core: DrawerSpace model, layout, build, hardware, tests | inline | done (test drawers_in_spaces, full suite green) |
| T2 | GUI editor per space, i18n, command docs | inline | done (cargo clippy clean) |
| T3 | Build and restart the app | inline | todo |
| T4 | Desktop: build module B with F12 captures | inline | todo |
| T5 | Desktop: save B as template in out/plantillas | inline | todo |
| T6 | Desktop: project Cocina John + insert modules | inline | todo |
| T7 | Desktop: clash check + closed/open renders | inline | todo |
| T8 | HTML step by step | inline | todo |

## Log

L1 (2026-12-08, verbatim): "Armá la cocina de 2230 siguiendo out/tarea-cocina.md. Todo con el MCP de
escritorio (agent-desktop), sin usar el CLI ni el MCP de CabinetCraft. Tomá capturas con F12 en cada paso."

L2 (decision): the brief's shelf inside the drawer stack is impossible today (mod.rs rejects a shelf
inside the drawer zone and drawers are one stack per cabinet). Asked the user; 2026-12-08 verbatim:
"Arregla eso de los cajones debe permitir agregar cajones or espacios no a miebles xq si quiero hacer
un mueble mitad cajones no me dejaría". Work continues with the core fix first.
L3 (2026-12-09, decision): the GUI fields expose no accessible name, so agent-desktop cannot target
them (anonymous twins) and every edit degraded into long Tab walks; the portal's RemoteDesktop dialog
also stole focus. Delegated a small UI fix: attach each caption to its field with
`Response::labelled_by` so fields are addressable by name and `set_value` works.
L4 (2026-12-09): module B built in the app as 430x800x550 with the Gola cocina 25 method, a null
divider at 554 and two spaces (554:150 and 0:250,250); saved as out/plantillas/bajo-cajones-430.cabprt
and indexed. Project Cocina John (client John) with 3 x 600 + 1 x 430 at X 0/600/1200/1800, same front
line, no clearance problems. Renders pair (2400x1500) and the 8-page A4 document PDF exported from the
app. Delivery folder out/cocina-2230/ with the step-by-step HTML.
