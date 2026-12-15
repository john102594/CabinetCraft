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
| T1 | S1 | Núcleo: `ops::template_build` y `ops::part_build` con escritura atómica y tests | inline | pendiente | |
| T2 | S1 | Núcleo: `ops::project_build` y `ops::scene` con tests | inline | pendiente | |
| T3 | S4 | Comandos: `template` en los add, overrides+`next_to` en `instance.add`, `Session::preview` para `dry_run` | inline | pendiente | |
| T4 | S2,S3 | MCP: server concurrente (reader + workers), routing stateless, `source`/`return` en render y PDF | inline | pendiente | |
| T5 | S1,S2,S4,S5 | MCP: tools nuevas, batch y `dry_run`, `summary`, schemas y descripciones | inline | pendiente | |
| T6 | S2,S4,S5 | Tests del protocolo MCP: concurrencia, rutas, batch, scene, PDF/render por ruta | inline | pendiente | |
| T7 | S7 | docs/MCP.md, agente y skill | inline | pendiente | |
| T8 | S1-S7 | Verificación final: fmt, clippy, tests del workspace, prueba real de cocina | inline | pendiente | |

## Log

L1 (2026-12-14): «Dale procede en una nueva rama valida que los cambios apliquen para todas las toll la de crar pieza, proyecto, render y la de generar pdf».
L2 (2026-12-14): rama `feat/mcp-fast` desde `feat/cut-optimizer` (2186669). Antes de empezar se commitearon dos cambios que estaban sin commitear en el árbol (`637f823` render_photo + tools compartidas sobre el proyecto; `bd75102` el agente `disenador-muebles`).
