# Asistente de IA integrado: conectores, panel derecho y memoria por documento

Objetivo: integrar en la GUI un chat de IA con conectores configurables (OpenAI, OpenCode Go y otros proveedores conocidos), visible como panel derecho y con memoria persistente por mueble (`.cabprt`) o proyecto (`.cabprj`). Fase acordada inicialmente: conectores + panel + memoria; la ejecución de comandos de diseño sobre el documento queda para la fase siguiente. Rama: `feat/ai-assistant` (creada desde `feat/cabinet-methods`, no desde `main`). Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace --exclude guillotine`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — Conectores y configuración de tokens.**
Nuevo crate `crates/assistant` (`cabinetcraft-assistant`) independiente de egui/CLI/MCP con la configuración de conectores (`Config`, `Connector`, `Protocol`) y presets para OpenAI, OpenCode Go, Anthropic, Google Gemini, OpenRouter, DeepSeek, Groq, Mistral, xAI, Ollama y un conector personalizado OpenAI-compatible. Cada conector guarda nombre, protocolo (`openai` compatible o `anthropic`), URL base, modelo y token; OpenCode Go usa la URL base `https://opencode.ai/inference/go/openai/v1` y admite el header `x-opencode-session`. La configuración se guarda en `~/.config/cabinetcraft/ai.json` con permisos `0600` en Unix (nunca dentro de `.cabprt`/`.cabprj`) y el token queda enmascarado en la interfaz. Hay prueba de conexión por conector.
Citas: «poder configurar un token con diferentes conectores configurarle el de open ai el de opencode go los mas conocidos».

**S2 — Chat con streaming.**
El crate expone un cliente de chat con streaming por SSE para protocolo OpenAI-compatible (Chat Completions) y Anthropic Messages, con mensajes de sistema/usuario/asistente, manejo de errores HTTP/JSON y cancelación cooperativa. La GUI muestra la respuesta en vivo mientras llega y permite Detener.
Cita: «integrar un chat ia en la app».

**S3 — Panel derecho y ajustes de IA en la GUI.**
La GUI agrega un panel lateral derecho (egui `Panel::right`) activable desde la barra superior y una ventana de ajustes de IA. El panel muestra la conversación, selector de conector/modelo, estado de la respuesta, campo de entrada, botón Enviar/Detener, botón Nuevo chat y acceso a ajustes. La ventana permite agregar presets, editar/eliminar conectores, marcar el conector activo, enmascarar el token y probar la conexión. Funciona en el editor de mueble y en la ventana de proyecto.
Cita: «Ese chat quedaría como un menu a la derecha».

**S4 — Memoria por mueble o proyecto.**
Cada conversación se asocia al documento activo: `part:<ruta canónica .cabprt>` para un mueble, `project:<ruta canónica .cabprj>` para un proyecto; los documentos sin guardar usan una clave temporal de sesión (`part-unsaved:<slot>`). Las conversaciones se persisten en `~/.config/cabinetcraft/chats/<hash>.json` y se cargan al cambiar de pestaña o abrir otro documento. Al guardar un mueble nuevo o hacer «Guardar como», la conversación se migra de la clave temporal/vieja a la ruta nueva. «Nuevo chat» borra únicamente la conversación del documento activo. El pedido al modelo incluye un resumen del documento activo (tipo, nombre, materiales y conteos) y una ventana reciente del historial.
Cita: «debe tener memoria por mueble o proyecto».

**S5 — Compatibilidad, documentación y verificación.**
Los formatos `.cabprt`/`.cabprj` no cambian; los archivos de configuración y chats son nuevos y opcionales. Se documenta en `docs/AI.md` y se actualiza `docs/ARCHITECTURE.md`. Tests de crate para configuración, almacenamiento, parsing SSE y streaming con servidor local simulado; `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace --exclude guillotine` en verde. La GUI se verifica compilando y, si el entorno lo permite, con captura de la ventana.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Crate `cabinetcraft-assistant`: configuración, presets y almacenamiento seguro | inline | hecho | `config::tests::presets_include_the_expected_providers`, `config_round_trip_and_permissions`, `adding_duplicates_gets_unique_ids_and_removing_moves_active`, `debug_hides_the_token`; `ai.json` 0600 en Unix |
| T2 | S2 | Cliente HTTP/SSE OpenAI-compatible y Anthropic + prueba de conexión | inline | hecho | `chat::tests::streams_openai_compatible_deltas`, `parses_anthropic_text_deltas`, `test_connection_reads_the_reply`, `reports_http_errors_with_the_provider_message`; servidor local simulado en los tests |
| T3 | S4 | Store de conversaciones por documento, migración y ventana de historial | inline | hecho | `store::tests::round_trip_per_document`, `history_drops_empty_messages_and_limits_the_window`, `migrate_moves_a_conversation_to_the_saved_path`, `remove_clears_only_that_document`, `disabled_store_keeps_nothing_on_disk`; `assistant::tests::chat_memory_follows_the_document_and_migrates` |
| T4 | S3 | Panel derecho de chat, ventana de ajustes y ganchos en la GUI | inline | hecho | `apps/gui/src/assistant.rs` (`Panel::right`, ventana `AI settings`, selector, Enviar/Detener/Nuevo chat, prueba de conexión), botón `IA` en la barra, acceso desde `Settings` y rekey en `save_to`; captura headless con `isla-1200.cabprt` mostrando el panel y la memoria del documento |
| T5 | S5 | i18n, docs (`docs/AI.md`, `docs/ARCHITECTURE.md`), tests y verificación final | inline | hecho | traducciones es/ru; `docs/AI.md`; `cargo fmt --all --check` limpio; `cargo clippy --workspace --all-targets -- -D warnings` limpio; `cargo test --workspace --exclude guillotine` verde (16 suites OK; 13 tests del crate assistant, 80 de GUI, 248 de core) |

## Log

L1 (2026-12-26): «Quiero hacer una mejora importante quiero integrar un chat ia en la app y poder configurar un token con diferentes conectores configurarle el de open ai el de opencode go los mas conocidos y poder pedir disñeos directamente dentro de la herramienta y ver como se.construyen como lo hacemos?»
L2 (2026-12-26): «Ese chat quedaría como un menu a la derecha y debe tener memoria por mueble o proyecto».
L3 (2026-12-26): «Dale en una nueva rama obviamente no sobre la de main».
L4 (2026-12-26): rama `feat/ai-assistant` creada desde `feat/cabinet-methods` (el trabajo previo de diseño/MCP/documentos todavía no está mergeado a `main`). Se confirma el plan de fases 1–2: conectores + panel derecho + memoria; la ejecución de comandos queda para la fase siguiente. Nota: `.opencode/agents/disenador-muebles.md` ya estaba modificado en el árbol de trabajo y no se toca.
L5 (2026-12-26): implementación de la fase 1–2. Crate `cabinetcraft-assistant` con `config.rs` (presets OpenAI, OpenCode Go, Anthropic, Gemini, OpenRouter, DeepSeek, Groq, Mistral, xAI, Ollama y custom; `ai.json` 0600), `chat.rs` (SSE OpenAI-compatible y Anthropic, cancelación, `test_connection`) y `store.rs` (conversaciones por clave de documento, hash FNV-1a, migración, límite de historial 32). GUI: `assistant.rs` con panel derecho, ventana de ajustes, selector de conector, streaming en vivo, memoria por mueble/proyecto, rekey al guardar, resumen del documento en el prompt de sistema; botón `IA` en la barra y acceso desde Ajustes; traducciones es/ru; `docs/AI.md` y `docs/ARCHITECTURE.md`.
L6 (2026-12-26): verificación: `cargo fmt --all --check` OK; `cargo clippy --workspace --all-targets -- -D warnings` OK; `cargo test --workspace --exclude guillotine` OK (13 tests assistant, 80 GUI, 248 core, resto de suites OK). Captura headless de la GUI con `isla-1200.cabprt`: panel `Chat IA` visible a la derecha, memoria `isla-1200.cabprt`, selector de conector y botón `Configurar IA`; textos en español. Commits de la rama: `cd4c2ad` (crate assistant y docs), `107cfe7` (panel GUI, ajustes, i18n y feature doc).
