# Mejoras de diseño: método de carcasa abierta, canto de puertas, project_build y ayuda MCP

Objetivo: llevar la construcción de los bajos sin tapa ni fondo (gola estructural y listones traseros de 7 cm) a un método de fabricación, darle al esquinero la misma paridad, agregar canto propio de puertas, completar `project_build` con rotación y sincronización por ruta y bajar el contexto del MCP con una tool de ayuda. Rama: `feat/cabinet-methods`. Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace --exclude guillotine`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — Carcasa abierta como método de fabricación.**
`Method` gana una regla `carcass` con `top` (tapa superior, `true` por defecto), `back` (fondo trasero, `true` por defecto) y `rear_rail` (alto de los listones traseros arriba y abajo, mm, `0` por defecto); los archivos viejos y los métodos existentes conservan su comportamiento por defecto. `method.add`/`method.set` aceptan `carcass` y validan `rear_rail ≥ 0`. En la GUI (ventana de métodos) se pueden editar las tres reglas.
Un gabinete con método `carcass.top = false` no genera tapa superior, su espacio interior no descuenta el espesor de tapa y el perfil gola queda a tope de mueble; con `carcass.back = false` no genera fondo aunque el gabinete tenga material de fondo; con `carcass.rear_rail = 70` genera dos travesaños traseros de 70 mm entre laterales (arriba a tope y abajo a piso si el zócalo lo cubre), con claves propias para `part.set`.
Citas: «Para el primer ítem lo funerarias como un método de fabricación no?»; «Todos los muebles de abajo van sin fondo trasero y arriba va es un marmol asi que no debe llevar tabla superior solo la estructura en listones de 7cm alante el mismo perfil gola es estructural atrás se coloca una tira de 7cm arriba y abajo para dar estructura asi en todos los gabinetes inferiores».

**S2 — Paridad del esquinero con el gabinete.**
`Corner` gana `method`, `style`, `handle`, `handle_length`, `handle_position` y `gola`, con las mismas reglas que `Cabinet` (`apply_fronts`, `door_style`, `handle_kind`), y `corner.add`/`corner.set` validan el método y lo copian al proyecto. El esquinero respeta `carcass` del método (sin tapa/fondo, travesaños traseros en las dos alas), el gola 25 acorta las puertas y agrega el perfil en las dos alas, el estilo de puerta (flat/gola/frame/glass) y las manijas (bar/knob) se generan sobre sus dos puertas; el gola reemplaza las manijas.
Cita: «Darle al esquinero la misma paridad que al Cabinet (gola 25, método, manijas…)».

**S3 — Canto propio de puertas.**
`Cabinet` gana `door_edge: Option<String>`; si está, las hojas de puerta (flat/gola/frame/glass) usan ese canto, si no cae al `edge` del mueble. `cabinet.add`/`cabinet.set` lo aceptan por serde y el editor de gabinete de la GUI lo ofrece. `part.set`/`part.clear` siguen funcionando sobre piezas generadas (claves como `1:door:0`, `1:left-side`).
Cita: «Overrides por pieza generada + canto de puertas (MOD-001 / DOC-013)» (punto aceptado de la propuesta).

**S4 — `project_build`: rotación por ítem y sincronización.**
Cada ítem de `project_build` acepta `rotation` (grados) y la instancia queda rotada en la misma llamada; el resultado incluye `rotation`. Un ítem `{id, sync: true}` actualiza el snapshot de la instancia existente desde su `.cabprt` (conservando overrides) y acepta además `name`, `position`, `rotation` y overrides para aplicarlos en la misma llamada; el resultado marca `synced: true`. Todo sigue siendo atómico: un fallo deja el archivo como estaba.
Cita: «Los items no aceptan `rotation`… Actualizar módulos editados exige `assembly_open` + `instance.sync` + `assembly_save`» (punto aceptado de la propuesta).

**S5 — Ayuda MCP bajo demanda.**
Nueva tool stateless `help`: sin argumentos devuelve los nombres de comandos por alcance (`design`, `assembly`, `drawing`, `render`); con `command` devuelve `{matches: [{scope, command, help}]}` y acepta `scope` opcional para desambiguar nombres repetidos. Las descripciones de `command`, `assembly_command`, `drawing_command` y `renderdoc_command` dejan de incrustar la lista completa de comandos y remiten a `help`; `initialize` lo menciona. `docs/MCP.md` documenta la tool.
Cita: «descripciones compactas y referencia de comandos consultable (p. ej. `catalog {what: "commands"}` o `help {cmd}`)» (punto aceptado de la propuesta).

**S6 — Compatibilidad y documentación.**
Los formatos `.cabprt`/`.cabprj` siguen siendo compatibles (campos nuevos opcionales con default); las tools y comandos existentes siguen funcionando; `docs/MCP.md`, `docs/AGENTS.md`, el agente `disenador-muebles` y el skill `cabinetcraft` quedan al día.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | `Method.carcass`, validación, generación del gabinete (sin tapa/fondo, gola a tope, travesaños traseros) y editor GUI | inline | hecho | `carcass_rules_in_the_method_build_open_bases`, `carcass_rules_work_with_drawers`; ventana de métodos con Top panel/Back panel/Rear rail |
| T2 | S2 | `Corner` con método/estilo/manija/gola y `carcass` en las dos alas | inline | hecho | `corner_follows_the_method_open_carcass_and_gola`; `corner_handles` en `furniture` |
| T3 | S3 | `Cabinet.door_edge` en hojas de puerta, GUI y docs | inline | hecho | `door_edge_overrides_the_cabinet_edge_on_door_leaves`; control en el editor de gabinete |
| T4 | S4 | `project_build` con `rotation` y `{id, sync: true}` + tests | inline | hecho | `project_build_rotates_items_and_syncs_existing_instances` |
| T5 | S5 | Tool MCP `help`, descripciones compactas, docs y tests | inline | hecho | `help_lists_commands_and_returns_one_command`; `tools/list` 43 184 → 22 036 bytes |
| T6 | S6 | Docs, agente y skill; verificación final fmt/clippy/tests | inline | hecho | `docs/MCP.md`, `docs/AGENTS.md`, agente y skill; `cargo fmt --check` y clippy limpios; `cargo test --workspace --exclude guillotine` verde (246 tests de core); commits 6f9279a, b8b6474, 9d630af |

## Log

L1 (2026-12-15): «Para el primer ítem lo funerarias como un método de fabricación no? Y de acuerdo con los demas implementalos».
L2 (2026-12-15): rama `feat/cabinet-methods` desde `main` (21409f5). Se acuerda con el usuario implementar los puntos 1–4 de la propuesta; el punto 1 (bajos sin tapa ni fondo, gola estructural, travesaños traseros y paridad del esquinero) se modela como regla del método de fabricación.
L3 (2026-12-15): T1 y T2 hechos: `Method.carcass` (`CarcassRule {top, back, rear_rail}`) con default compatible, validación en `method.add`, generación del gabinete (sin tapa/fondo, gola a tope, travesaños traseros con claves `back-rail-top/bottom`) y editor GUI; `Corner` con `method`, `gola`, `style`, `handle*`, reglas de `carcass` en las dos alas, gola en ambas alas, estilos y `corner_handles` en `furniture`. Tests de core en verde.
L4 (2026-12-15): T3 y T4 hechos: `Cabinet.door_edge` en las hojas de puerta (fallback a `edge`) y control en el editor GUI; `project_build` acepta `rotation` por ítem y `{id, sync: true}` con `name/position/rotation/overrides` en una llamada atómica. Tests de core en verde.
L5 (2026-12-15): T5 hecho: tool MCP stateless `help {command?, scope?}`, descripciones compactas de `command`, `assembly_command`, `drawing_command` y `renderdoc_command` (remiten a `help`), `initialize` actualizado; `tools/list` bajó de 43 184 a 22 036 bytes. Test por stdio en verde.
L6 (2026-12-15): T6: docs/MCP.md, docs/AGENTS.md, agente `disenador-muebles` y skill `cabinetcraft` actualizados; verificación final y commits por unidad.
L7 (2026-12-15): verificación final: `cargo fmt --all --check` limpio, `cargo clippy --workspace --all-targets -- -D warnings` limpio, `cargo test --workspace --exclude guillotine` verde (246 tests de core; 5 tests MCP por stdio). Commits de la rama: `6f9279a` (método de carcasa, esquinero y canto de puertas), `b8b6474` (project_build con rotación y sync), `9d630af` (help MCP y descripciones compactas).
