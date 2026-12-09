# Assembly clearance and front travel

Branch: `feat/template-library-hardware`. Test runner: `cargo test -p cabinetcraft-core` plus `cargo check --workspace`.
Delivery: work-unit commits on the feature branch; push and PR stay with the user.

## Specs

S1. Clearance checks. The project validation reports an instance whose open door would hit a wall,
floor, ceiling or another instance, and a drawer that cannot pull out because another instance or a
wall is in front of it. The check is conservative (warns, never blocks a build) and reports the pair.

S2. Report. `assembly.validate` (or the existing check command) returns the findings with the
instance ids and a readable reason; the project window shows them where it already shows collisions.

S3. Tests. A wardrobe against a wall, two cabinets facing each other and a drawer against a wall each
produce one finding; a clear layout produces none.

## Tasks

| ID | Spec | Route | Status |
|---|---|---|---|
| T1 | Door swing and drawer pull geometry in core | inline | done |
| T2 | Validation command and report | inline | done |
| T3 | Project UI surface | inline | done |
| T4 | Tests, docs, commit | inline | done |

## Log

Evidence: `cargo test -p cabinetcraft-core --lib assembly::tests` 36/36, including a door against
a wall, a drawer against a wall, a clean layout and two facing instances. `project.validate` returns
`clearance`; the project window has Check clearances.
L1 (2026-12-08, verbatim): "Dale implementa la 1 y 2 ojo que hay otra sesión corriendo unas mejoras
que no afecten no se si lo trabajas en un nuevo worktree y cuando lo termines recuerda arrancar con la
tercera feature"

Approved scope, from the assistant's previous message, item 3:
- Validación de ensamble: holguras y recorrido de puertas/cajones (AS-002). Hoy solo hay colisión de
  cajas; falta detectar que una puerta no abre contra la pared o el mueble vecino.
