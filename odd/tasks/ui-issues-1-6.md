# Fix issues #1–#6 (GUI UX, snapping, dimensions, doors)

Objective: fix GitHub issues #1–#6 on branch `fix/issues-1-6`, then merge into `main`. Runner: `cargo test --workspace` (+ `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`). Delivery: local merge to `main` as requested.

## Specs

- S1 (issue #1): "en el menu de crear nuevo al dar doble click sobre lo que deseo crear deberia darse sig automaticamente, el boton de avanzado no debe existir si igual al dar siguiente pide la misma info, agregar un preview de la plantilla seleccionada en la misma vista asi se que estoy seleccionando, @pasted-image-1.png, no debe solicitarme cajones, el tipo de montaje tambien deberia actualizar en el mismoo previeew que agrega eso, el preview deeba actualizarce con esa configuracion inicial"
- S2 (issue #2): "permite que al mover piezas manualmente por ejemplo un frente se púedan enlazar a esquinas cercanas solo en el eje que se esta moviendo,"
- S3 (issue #3): "permitir ingresar formular en las dimensiones ejemplo 150+20"
- S4 (issue #4): "este panel deberia aparecer en la barra de la izquierda como un panel de configuracion que oculta el de parametros y vista de arbol al dar click o insetar debe cerrarlo y solo debo poder ingresar otro volviendo a dar el el icono deseado" (panel shown: "Panel frontal en un hueco")
- S5 (issue #5): "hay un error al agregar puertas si yo le coloque sobnremedida a una pieza @pasted-image-1.png como la superiuor el espacio disp no esta descontando eso generando intersecciones"
- S6 (issue #6): "ademas en tipo esta metiendo todo pero una cosa es sencilla o doble y otra cosa es encastrada o sobreponer eso son cosas diferentes puede ser una puerta doble encastrada o una de sobreponer"

Linked issues: https://github.com/john102594/CabinetCraft/issues/1 .. /6. Issue bodies hold acceptance details.

## Tasks

- T1 (S3, #3): formula input in dimension fields — inline — done (ca11a2e)
- T2 (S1, #1): New document wizard (double-click, remove Advanced, preview, no Drawers, mount in preview) — inline — done (ca11a2e)
- T3 (S2, #2): snap moved parts to nearby corners on drag axis — inline — done (3b3b1f4)
- T4 (S4, #4): tool options as left sidebar pane hiding Structure/Properties, close on insert, reopen via icon — inline — done (a2d028b)
- T5 (S5, #5): door added into opening must not intersect oversized parts — inline — done (1c93bb0)
- T6 (S6, #6): separate door leaves from mounting (single/double × overlay/inset, sliding) — inline — done (a2d028b)

Route: all tasks direct inline; no Writer trigger (single coherent branch, no parallel writer units; evidence fits bounded batches). Work-unit commits kept under the 400-authored-line planning heuristic per commit.

## Log

- L1 (2026-12-27): User request verbatim: "ok procede a corregir cada una de esas issues en una nueva rama y luego unelas a main cuando termines". Issues #1–#6 were dictated earlier in the session and filed via `gh issue create --repo john102594/CabinetCraft`.
- L2 (2026-12-27): Implemented T1–T6 on `fix/issues-1-6`.
  - T2: cards support `double_clicked` → select + Next; "Advanced…" removed; Drawers field removed (template value remains); live preview drawn in the Parameters view (doors/drawers/plinth/corner/countertop + mount cues for all MountKind values).
  - T1: dimension fields use `expr::add` (New dialog, project/instance, wall/room, cut sheet/kerf/trim, method values, catalog thickness/sheet/edge sizes, drawing view widths/offset, render output/target/light positions); parser test covers `150+20`.
  - T3: `snap.rs` snaps moved union box to nearby parts' corner coordinates along the dragged axis only (8 px reach, nearby filter on other axes); viewport shows green cross + readout; tests cover release, closest corner, far parts, axis-only offset, viewport integration.
  - T4: active tool config renders in left sidebar (`Panel::left("tool_config")`); effective dock layout replaces left column with Model only so Structure/Properties/Library hide and user layout stays untouched; successful fill insert, modify apply, fastener apply close the tool; draw already closed via `take`; re-open via toolbar icon toggles. Tests cover layout hiding and fill close/reopen.
  - T5: `span()` clamps overlay/half-overlay door and drawer spans at the inner face of boundary parts that cross the front slab (oversize toward front). Core test `overlay_door_discounts_an_oversized_top` asserts door height 700 and no overlap with any cabinet part.
  - T6: replaced mixed `DoorType` with independent `DoorSystem` (Hinged/Sliding), `DoorLeaves` (Simple/Double) and `DoorMount` (Overlay/Half overlay/Inset); `fill_at` maps them to `door.add {mount, double}`; UI shows separate Leaves and Mounting controls, sliding keeps its own branch. Test covers enum mapping/lists.
  - Docs: ARCHITECTURE desktop layout, help EN/ES drag snap; new i18n keys Preview/snap corner/Half overlay in es/ru.
- L3 (2026-12-27): Verification: `cargo fmt --all`; `cargo check --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` all green (including new tests: preview_reflects_template_mount_and_fields, formula 150+20, snap tests + viewport drag_snaps_corner_on_the_moved_axis_only, tool_config_layout_hides_structure_and_properties, inserting_with_the_fill_tool_closes_its_panel_and_icon_reopens_it, overlay_door_discounts_an_oversized_top, door_options_are_independent_leaves_and_mounting). Merged `fix/issues-1-6` into `main` with `--no-ff`.
