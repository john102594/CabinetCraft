# Part-level editing: persistent identity, per-joint priority, signed oversize

Objective: let the user select any built part (including template-generated ones) and edit it without exploding its cabinet.
Branch: `feat/part-level-editing` from `main` @ 0742ed3. Delivery: ask-on-risk. Forecast: ~1450 authored lines.
Test runner: `cargo test -p cabinetcraft-core` (focused), `cargo test --workspace` (suite), `cargo clippy --workspace --all-targets -- -D warnings`.

## Specs

### S1 — Properties shows the selected part first, and edits it

User verbatim: "en el menu propiedades debe darme primero las propiedades de la pieza selecionada no la del mueble y permitirme cambiar la posicion de la pieza el material de la pieza, incluso los lados a cantear de la pieza"

Scope: the Properties pane leads with the selected part's own editable properties (position, material, edge-banded sides); the owning cabinet editor moves below or behind a disclosure. Applies to template parts and tree parts.
Acceptance: selecting a cabinet's left side shows that part's position/material/edges as editable controls; changing them issues core commands (never direct Project mutation) and the rebuilt geometry reflects the change; the cabinet editor is still reachable.
Checks: core command tests for each edited field; GUI test that the pane renders part controls before cabinet controls.

### S2 — Convert a panel to "nulo"

User verbatim: "e incluso la opcion de convertir el panel en nulo"

Status: BLOCKED on a product definition. The concept does not exist in the code. Asked twice, not yet answered. Candidate meanings: (a) part stays in the model but is excluded from cut list and estimate, (b) part with no material/thickness kept as a reference, (c) delete the part leaving the opening.
Acceptance: pending definition. No implementation until the user picks one.

### S3 — Per-joint priority against connected parts

User verbatim: "tambien me debe permitir selecionar la prioridad de la pieza contra las que estan conectadas ejemplo si un lateral es prioritario sobre la superior quiere decir que queda el lateral por fuera y el sup por dentro pero si yo doy click en el sup y le digo que es prioritario sobre el lateral me lo pone por fuera modificando las medidas de ambos paneles"

Scope: priority becomes a per-joint relation between two connected parts, overriding the method-level rule. Flipping it resizes BOTH parts at build time; the cabinet stays parametric.
Acceptance: with sides priority, left side runs full height and top sits between; declaring top priority over the left side makes the top run full width and the side shorten by the top thickness; both cut sizes change; reversing restores the original sizes exactly. Priority cycles are rejected with a structured error.
Checks: core tests for both directions, round-trip restore, cycle rejection, and a regression test that the existing method-level Sides/TopBottom behavior is unchanged when no per-joint override exists.

### S4 — Signed oversize relative to another part

User verbatim: "tambien que me permita dar una sobremedida positiva o negativa a un panel con respecto a otro por ejemplo una puerta con respecto a su lateral iz una sobre medida de -1mm quiere decir que la puerta se vuelve 1mmm menos ancho y se solapa 1 mm por dentro"

Scope: a signed delta on one part referenced to another part, applied at build time.
Assumption (marked, to be confirmed): the delta applies to the referencing part's dimension on the axis facing the referenced part. The phrase "se solapa 1 mm por dentro" is read as the edge moving inward into the opening; if the user means the door covers 1 mm less of the side (position change, not only size), the geometry differs and S4 is rewritten.
Acceptance: door with -1 mm against the left side is 1 mm narrower on that side; +1 mm is 1 mm wider; 0 restores; the referenced part is unchanged; an unknown reference is refused.
Checks: core tests for negative, positive, zero, unknown reference, and the existing door_gap behavior unchanged.

### S5 — Every part has its own id; deletion cascades to dependents

User verbatim: "Para el p2 y si hacemos que cada pieza tenga su id? Y listo eso si si borro una pieza y otras dependían de ella también se borrarían"

Scope: persistent part identity that survives rebuilds and list edits, plus referential integrity on delete.
Constraint from evidence: `Part.id == 0` for template parts and `panel.pos` is assigned by build order (design/mod.rs build), so a build-time index is NOT an identity. Template list elements need persistent uids; fixed roles need stable role keys.
Acceptance: adding a shelf before an overridden shelf does not retarget the override; removing a part removes or refuses its dependents (fasteners, priority pairs, oversize references); old `.cabprt`/`.dcraft` files load unchanged and gain ids on load.
Deletion semantics: template structural parts map to a parameter change or are refused (never cascade-delete the carcass); tree parts cascade to fasteners, holes and block children.
Checks: round-trip tests with old fixtures, insert-before-override stability, cascade tests, and a test that orphan fasteners no longer survive a delete.

### S6 — Scope split with the user's separate cutting-module work

User verbatim: "Creo que voy a trabajar la migración a rust del modulo de corte por otro lado mientras contigo implemento el 3 4 y 2"

Scope: P1 (sheet stock, multi-format optimization, cut order, PackingSolver) is OUT of this feature and owned by the user elsewhere.
Seam contract: this feature does not touch `nest.rs`, `cut.rs`, `Material.sheet`, or `cut.*` commands. Frozen interface: `design::build() -> Vec<Part>` and the public types of `nest`/`cut`.
Shared files with disjoint regions: `design/mod.rs` (user: Material/cut; this feature: Cabinet/Shelf/Part/overrides), `design/commands.rs` (user: cut.*; this feature: part commands), `lang/es.tsv` (append own keys at the end), `docs/ROADMAP.md`/`BACKLOG.md` (single owner at integration).

## Tasks

- T1 — S5, S1(core): persistent part identity + per-part overrides (position, material, edge sides) + commands + cascade on delete. Route: inline. Risk: item 1 (persisted format), item 3 (command contracts). Status: pending. Commit: —
- T2 — S3: per-joint priority resolved in build, cycle rejection, method-level regression tests. Route: inline. Risk: item 1. Status: pending. Commit: —
- T3 — S4: signed oversize against a reference part. Route: inline. Risk: item 1. Status: pending. Commit: —
- T4 — S1(GUI), S2: Properties pane leads with the selected part; deletion cascade surfaced; "nulo" option only after S2 is defined. Route: inline. Risk: none expected (GUI over existing commands). Status: pending. Commit: —

Verification plan: one independent verifier after T3 covers the whole core foundation (T1-T3 share one persisted-format change); T4 runs its focused tests and the suite inline. Native review per work-unit commit when RDD is enabled.

## Log

- L1 (user, verbatim): "bien quiro implementar un apartado de stoock de laminas donde creo la lamina con sus dimensiones y se les asigna un material ya creado en la lista de materiales, y esas dimensiones de laminas son las que va a usar el soft para optiomizacion de cortes y verificar cual formato de lamina le combiene mas para reducir el desperdicio, en el menu propiedades debe darme primero las propiedades de la pieza selecionada no la del mueble y permitirme cambiar la posicion de la pieza el material de la pieza, incluso los lados a cantear de la pieza e incluso la opcion de convertir el panel en nulo, tambien me debe permitir selecionar la prioridad de la pieza contra las que estan conectadas ejemplo si un lateral es prioritario sobre la superior quiere decir que queda el lateral por fuera y el sup por dentro pero si yo doy click en el sup y le digo que es prioritario sobre el lateral me lo pone por fuera modificando las medidas de ambos paneles, tambien que me permita dar una sobremedida positiva o negativa a un panel con respecto a otro por ejemplo una puerta con respecto a su lateral iz una sobre medida de -1mm quiere decir que la puerta se vuelve 1mmm menos ancho y se solapa 1 mm por dentro"
- L2 (user, verbatim): "Para el p2 y si hacemos que cada pieza tenga su id? Y listo eso si si borro una pieza y otras dependían de ella también se borrarían ñ, para el p1 podríamos migrar el solver solo la parte de guillotina a rust e implementarlo acá tal cual ? Solo guillotina xq ese modulo tiene muchas otras cosas y te químicas si permite mandar el.mismo tipo de material con diferentes medidas aca puedes leer incluso la documentación de como funciona todo el modulo https://fontanf.github.io/packingsolver/rectangleguillotine.html"
- L3 (user, verbatim): "Creo que voy a trabajar la migración a rust del modulo de corte por otro lado mientras contigo implemento el 3 4 y 2"
- L4 (user, verbatim): "Ya todo quedo commiteado y pusheado a main en el otro podemos arrancar con los p2 p3 y 4m"
- L5: Base verified: main == origin/main @ 0742ed3 ("feat: add multi-document CAD workspace and UI overhaul", 54 files, +12024/-313), working tree clean. Worktree ../CabinetCraft-p2p3p4 created on feat/part-level-editing; session moved there. Baseline cargo check + test launched in background with a shared CARGO_TARGET_DIR.
- L6: Evidence gathered at HEAD: Shelf has no id (design/mod.rs:154); remove_any does not prune fasteners (design/actions.rs:270); Priority is a global method rule Sides|TopBottom (design/methods.rs:12, applied design/mod.rs:1215-1273); properties_panel is read-only part info plus the cabinet editor (apps/gui/src/main.rs:2521); panel.pos is assigned by build order; fastener_joints matches template parts by TRANSLATED name (design/mod.rs) — noted as a pre-existing fragility, out of scope for this feature.
- L7: S2 ("panel nulo") remains undefined after two questions; T4 proceeds without it and the option stays out until the user answers.
