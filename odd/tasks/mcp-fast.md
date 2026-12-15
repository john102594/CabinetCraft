# MCP rápido: tools por archivo, server concurrente y respuestas compactas

Objetivo: que el agente de muebles arme un proyecto de varios módulos con muchas menos llamadas (y pueda emitir llamadas en paralelo): tools sin sesión por ruta para pieza, proyecto, render y PDF; server MCP concurrente; comandos batch; documentación y agente al día. Rama: `feat/mcp-fast` (apilada sobre `feat/cut-optimizer`). Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — Tools sin sesión, por archivo.** `template_build`, `part_build`, `project_build` y `scene` crean/editan/leen un `.cabprt` o `.cabprj` en la ruta indicada sin depender del documento abierto; escriben atómicamente y devuelven resumen compacto.
Cita: «tools sin sesión, por ruta» y «valida que los cambios apliquen para todas las toll la de crar pieza, proyecto, render y la de generar pdf».
Aceptación: con el server recién iniciado (sin `project_new`/`assembly_new`), `template_build` crea un `.cabprt`, `part_build` lo edita, `project_build` arma el `.cabprj` con las instancias y `scene` devuelve el JSON compacto.

**S2 — Server concurrente.** El MCP atiende pedidos en paralelo con respuestas correlacionadas por `id`; las tools con sesión se serializan; dos escrituras al mismo archivo se serializan; las tools por ruta corren concurrentes.
Cita: «paralelizar llamados a mcp».
Aceptación: dos requests simultáneos desde el cliente devuelven cada uno su respuesta; dos `part_build` en paralelo a rutas distintas no se pierden; dos al mismo archivo no lo corrompen.

**S3 — Todas las familias aceptan ruta explícita.** Render (`render_photo`, `render_iso`, `render_front`) y PDF (`document_pdf`, `export`) aceptan `source` (ruta) además del documento abierto; `render_*` aceptan `return: "image" | "path"`.
Cita: «la de crar pieza, proyecto, render y la de generar pdf» y «opción de devolver solo la ruta».
Aceptación: `render_photo {source, path, return:"path"}` y `document_pdf {source, path}` funcionan sin documento abierto y en paralelo con otras tools.

**S4 — Comandos más expresivos.** `cabinet.add`, `corner.add` y `countertop.add` aceptan `template: "<id>"`; `instance.add` acepta overrides (`width`, `height`, `depth`, `material`, …) y `next_to: {id, side, gap}`; `command` y `assembly_command` aceptan `commands: [...]` (batch) y `command` acepta `dry_run: true`.
Cita: «cabinet.add acepta template», «batch commands», «dry_run».
Aceptación: `cabinet.add {template:"bajo-cajones", material, width}` crea el mueble; `instance.add` con override y `next_to` deja la instancia junto a la anterior; un batch con error a mitad informa el paso.

**S5 — Respuestas compactas.** Las tools nuevas devuelven solo `{path, ids, conteos}`; `parts` y `assembly_parts` aceptan `summary: true` (solo conteos y materiales); `render_*` con `return: "path"` no mandan la imagen.
Aceptación: las respuestas nuevas no superan unas pocas líneas; `summary` devuelve conteos.

**S6 — Compatibilidad.** Las tools y comandos existentes siguen funcionando igual; los formatos `.cabprt`/`.cabprj` no cambian; los tests actuales del MCP y del core siguen verdes.

**S7 — Documentación y agente.** `docs/MCP.md` lista las tools nuevas, la concurrencia y la receta; el agente de muebles y el skill usan la receta nueva (paralelo para módulos faltantes, `project_build` final).

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Núcleo: `ops::template_build` y `ops::part_build` con escritura atómica y tests | inline | hecho | 8499f3c — 4 tests de ops |
| T2 | S1 | Núcleo: `ops::project_build` y `ops::scene` con tests | inline | hecho | `ops::project_build`/`scene` con next_to, overrides, comandos batch y archivo intacto al fallar (7 tests de ops) |
| T3 | S4 | Comandos: `template` en los add, overrides+`next_to` en `instance.add`, `Session::preview` para `dry_run` | inline | hecho | ef52804 — tests en design/tests.rs y assembly.rs |
| T4 | S2,S3 | MCP: server concurrente (reader + workers), routing stateless, `source`/`return` en render y PDF | inline | hecho | b6e6957 — `serve` con pool, `PathLocks`, `fast.rs` |
| T5 | S1,S2,S4,S5 | MCP: tools nuevas, batch y `dry_run`, `summary`, schemas y descripciones | inline | hecho | b6e6957 — schemas en `tools()` |
| T6 | S2,S4,S5 | Tests del protocolo MCP: concurrencia, rutas, batch, scene, PDF/render por ruta | inline | hecho | 9818201 — `apps/gui/tests/mcp_fast.rs`, 3 tests por stdio |
| T7 | S7 | docs/MCP.md, agente y skill | inline | hecho | docs/MCP.md, docs/AGENTS.md, `.opencode/agents/disenador-muebles.md`, skill `cabinetcraft` |
| T8 | S1-S7 | Verificación final: fmt, clippy, tests del workspace, prueba real de cocina | inline | hecho | fmt y clippy limpios; `cargo test --workspace --exclude guillotine` 409 ok; guillotine: 407 ok (su `tree_search_integration` necesita `--test-threads=1` en esta máquina: en paralelo lo mata el OOM); humo por stdio: cocina de 3 módulos + mesada + PDF + render en 12 llamadas y 0,12 s |

## Log

L1 (2026-12-14): «Dale procede en una nueva rama valida que los cambios apliquen para todas las toll la de crar pieza, proyecto, render y la de generar pdf».
L2 (2026-12-14): rama `feat/mcp-fast` desde `feat/cut-optimizer` (2186669). Antes de empezar se commitearon dos cambios que estaban sin commitear en el árbol (`637f823` render_photo + tools compartidas sobre el proyecto; `bd75102` el agente `disenador-muebles`).
L3 (2026-12-15): T1–T3 hechos en el core: `crates/dowel/src/ops.rs` con `template_build`, `part_build`, `project_build` y `scene`; `templates::by_id`; `cabinet.add`/`corner.add`/`countertop.add` con `template`; `instance.add` con overrides y `next_to`; `Session::preview`. Tests del core: 240 de lib + integración en verde.
L4 (2026-12-15): T4–T6 hechos: `serve()` con reader + pool de workers (`handle_line`, `call_tool`), `Shared { server: Mutex<Server>, paths: PathLocks, out }`; `fast.rs` con las tools por ruta y el render/PDF/export compartidos; batch atómico en `command` y `assembly_command`; `dry_run`; `summary` en `parts`/`assembly_parts`; `render_*` con `source`/`path`/`return`. Tests nuevos por stdio en `apps/gui/tests/mcp_fast.rs` (sin documento abierto, dos `template_build` en paralelo, dos `part_build` al mismo archivo serializados, batch + dry_run + summary).
L5 (2026-12-15): T7 hecho: docs/MCP.md, docs/AGENTS.md, agente `disenador-muebles` (receta de cocina con tools por ruta en paralelo y `project_build`) y skill `cabinetcraft`.
L6 (2026-12-15): T8 hecho. Verificación: `cargo fmt --all --check` limpio; `cargo clippy --workspace --all-targets -- -D warnings` limpio; `cargo test --workspace --exclude guillotine`: 409 ok, 0 fallos; los tests del motor vendorizado: 407 ok, con `tree_search_integration` pasando en 86 s solo con `--test-threads=1` (en paralelo los 9 tests juntos lo mata el OOM de la máquina; no es un cambio de esta rama). Humo real por stdio: 3 `template_build` en paralelo + `project_build` + `scene` + `render_front` por ruta + `document_pdf` por ruta + `assembly_open` + `run.countertop` + `assembly_save` + `assembly_validate` = 12 llamadas MCP en 0,12 s.
