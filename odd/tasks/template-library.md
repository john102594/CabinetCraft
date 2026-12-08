# Template library loop

Branch: `feat/template-library-hardware`. Test runner: `cargo test -p cabinetcraft-core` plus `cargo check --workspace`.
Delivery: work-unit commits on the feature branch; push and PR stay with the user.

## Specs

S1. Save a cabinet into the library from the part editor. File > "Save to library…" writes the open
part as `.cabprt` into a chosen folder, adds that folder to the library roots if it is missing,
indexes the file immediately, and makes it the part's file. Disabled when the model is read-only.

S2. Manage library roots from the interface. Libraries > "Library folders…" lists the roots, adds one
with a folder picker, removes one, and reindexes. The roots persist in `library-roots.json`.

S3. Library thumbnails. The project Library tab shows the cached preview of the selected entry and has
a "Render preview" action: a 480x360 PNG rendered with the existing helper into
`~/.config/cabinetcraft/library-thumbs/`, stored through `Index::set_thumbnail`.

S4. Index on save. Saving a part or a project that lies under a library root updates its row without a
manual reindex; an index failure never fails the save.

## Tasks

| ID | Spec | Route | Status |
|---|---|---|---|
| T1 | Core `Index::index_file`, `under_root`, tests | inline | done |
| T2 | Save to library and index on save | inline | done |
| T3 | Library folders window and menu entries | inline | done |
| T4 | Thumbnail rendering and display | inline | done |
| T5 | Docs, translations, commit | inline | done |

## Log

L1 (2026-12-08, verbatim): "Dale implementa la 1 y 2 ojo que hay otra sesión corriendo unas mejoras
que no afecten no se si lo trabajas en un nuevo worktree y cuando lo termines recuerda arrancar con la
tercera feature"

Approved scope, from the assistant's previous message, item 1:
- Botón "Guardar en biblioteca" desde el editor de muebles (hoy solo se puede agregar a un proyecto, no guardar).
- Gestión de carpetas raíz desde la UI (hoy solo se configuran al reindexar).
- Miniaturas en la lista: el campo existe en la BD pero nunca se genera.
- Indexado automático al guardar, en vez de reindexar a mano.

L2 (evidence): `cargo test -p cabinetcraft-core partlib` 10/10 and `i18n` 5/5 pass;
`cargo check -p cabinetcraft` clean. The thumbnail uses the existing render helper at 480x360.
L3: Working in a separate worktree (`~/.local/share/opencode/worktree/0752c1/template-library-hardware`)
because another session edits the main checkout.
