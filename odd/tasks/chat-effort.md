# Chat IA: effort configurable, lista real de paneles y herramientas de CabinetCraft

Objetivo: permitir elegir el effort del modelo desde chat/ajustes, pasarle al chat el listado real de paneles y partes del documento abierto (no solo conteos) y conectar herramientas de CabinetCraft al chat in-app para que pueda consultar y operar sobre el documento abierto. Rama: `feat/chat-effort` (desde `main`).

## Specs

**S1 — Effort seleccionable.**
`Connector` gana `effort` (vacío = default del proveedor). El chat y Ajustes de IA muestran un selector `Effort` con `Default` más los niveles del modelo (de `capabilities.reasoning.effort` cuando el proveedor los informa; fallback Low/Medium/High y XHigh/Max para Anthropic). Al cambiar se guarda en `ai.json`; las requests envían `reasoning_effort` (OpenAI-compatible) o `output_config.effort` (Anthropic).

**S2 — El chat ve el documento abierto.**
El contexto del sistema incluye el listado completo de paneles construidos del mueble (nombre, posición, designación, medidas de corte, espesor, material, cantos, agujeros, ranuras) y, en proyectos, las partes resueltas de cada instancia. Ya no responde “veo solo el resumen”.
Cita: «me respondio que no puede ver la lista de paneles … es como si no tuviera ojos en la app estando conectado con el mcp y teniendo el archivo abierto debería».

**S3 — Herramientas y skill conectadas al chat.**
El chat in-app hace tool calling real (OpenAI-compatible y Anthropic) con herramientas: `parts` (listado estructurado de paneles/partes), `help` (comandos y parámetros), `catalog` (materiales/cantos/herrajes/métodos/plantillas), `command` (ejecuta comandos de diseño en el mueble abierto) y `skill` (carga la skill `cabinetcraft` si está instalada). El loop ejecuta las tools en el hilo de la GUI, refresca el documento y continúa hasta la respuesta final.
Cita: «ademas tiene conectada ya las herramientas de cabinet craft mcp tools y skills?».

**S4 — Traducciones, docs, tests y verificación.**
Traducciones es/ru; docs/AI.md; tests de parsing de tool calls/effort/contexto; fmt/clippy/tests verdes.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Campo `effort`, selector en chat/ajustes y envío por protocolo | inline | hecho | `299dffa`; tests `sends_effort_and_tools_to_openai`, `sends_effort_and_tools_to_anthropic`, `efforts_come_from_metadata_or_protocol_fallback`, `config_round_trip_and_permissions` |
| T2 | S2 | Contexto completo de paneles/partes del documento | inline | hecho | `299dffa`; `part_context` lista todos los paneles; `project_context` + `parts_list_summary` listan partes resueltas |
| T3 | S3 | Tool calling en `cabinetcraft-assistant` + ejecución de tools/skill en GUI | inline | hecho | `299dffa`; tools `parts`, `help`, `catalog`, `command`, `skill`; loop en `main.rs` + `assistant.rs`; tests `streams_openai_tool_calls`, `history_keeps_tool_calls_and_results`, `tool_definitions_cover_the_cabinetcraft_tools`, `help_tool_lists_commands_and_parameters` |
| T4 | S4 | i18n, docs, tests y verificación | inline | hecho | `299dffa`; es/ru actualizados; `docs/AI.md`; `cargo fmt --check`, clippy y `cargo test --workspace --exclude guillotine` verdes |

## Log

L1 (2026-12-26): «tampoco me deja cambiafr el effort».
L2 (2026-12-26): «me respondio que no puede ver la lista de paneles … es como wsi no tviera ojos en el app estando conectado con el mcp y teniendo el artchivo abierto deberia».
L3 (2026-12-26): rama `feat/chat-effort` desde `main`.
L4 (2026-12-26): implementado T1-T4 en `299dffa`. Effort: `Connector.effort`, selector en chat y ajustes, `reasoning_effort` / `output_config.effort`, `list_model_info` con `capabilities.reasoning.effort`. Contexto: lista completa de paneles del mueble y partes resueltas del proyecto. Tools: tool calling SSE OpenAI/Anthropic, `parts`/`help`/`catalog`/`command`/`skill`, loop en el hilo de GUI con undo/refresh, tope de 8 rondas. Verificación: fmt, clippy `-D warnings` y workspace tests (excluyendo guillotine) verdes.
L5 (2026-12-26): reporte «El asistente usó demasiados pasos de herramientas y se detuvo» al pedir un panel ranurado de 450×1800 con listones de 50 mm. Diagnóstico en `~/.config/cabinetcraft/chats/5c4dd93d8c216fc5.json`: el modelo llegó a 8 rondas (4 tools iniciales, 7 help, project.get/panel.groove, 3 comandos individuales y 5 panel.add juntos) y todavía faltaban listones/canteado/verificación. Fix: tope de rondas 8 → 32, `Conversation::request_history` conserva el turno activo completo (último mensaje del usuario + todas sus tool calls/resultados) aunque supere `HISTORY_LIMIT`, y el system prompt pide agrupar tool calls independientes, evitar `project.get` y no repetir comandos exitosos. Test nuevo `request_history_keeps_the_whole_active_tool_turn`.
