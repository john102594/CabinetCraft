# Chat IA: selector de modelo, envío con Enter, botón icono y estilo

Objetivo: mejorar el panel de chat IA de la GUI para cambiar el modelo desde el propio chat, enviar con Enter (Shift+Enter para nueva línea), usar un botón de envío con icono y darle una estética más cuidada. Rama: `feat/chat-ui` (desde `main`). Runner: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --exclude guillotine`.

## Specs

**S1 — Selector de modelo en el chat.**
El panel derecho muestra, debajo del selector de conector, el modelo activo y permite cambiarlo con un desplegable cuando la lista de modelos del proveedor está cargada; si no lo está, la pide automáticamente al haber token/URL válidos y ofrece un botón `↻` para recargar. Cambiar el modelo actualiza la configuración del conector (`ai.json`) y el siguiente mensaje usa el modelo nuevo. Errores de carga visibles.
Cita: «ya conecta y deja configurar pero no me permite cambiar el modelo desde el chat».

**S2 — Enter envía y botón con icono.**
`Enter` sin modificadores envía el mensaje; `Shift+Enter` inserta una línea nueva. El botón de envío es un botón-icono (`➤`) con tooltip, sin la palabra «Enviar»; el texto de ayuda del campo lo indica.
Cita: «también quiero poder enviar con enter no con control enter y cambia el boton enviar por un icono».

**S3 — Estilo del chat.**
Cabecera con título y botón de engranaje-icono, pill de memoria del documento, tarjeta de configuración (conector/modelo/avisos), burbujas diferenciadas para usuario (alineadas a la derecha, tinte accent) y asistente (fondo control, borde sutil), estado vacío cuidado, y tarjeta de entrada con borde/redondeo y botón accent. Se mantiene el comportamiento existente de streaming, Detener, Nuevo chat y configuración.
Cita: «dale un estilo mas bello al chat».

**S4 — Compatibilidad, i18n y verificación.**
Traducciones es/ru de los textos nuevos; sin cambios en el core; fmt/clippy/tests verdes y captura headless del panel con el nuevo estilo/modelo.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Selector de modelo en el chat con autocarga/recarga y guardado | inline | hecho | `ui` del chat muestra el `Model` activo, pide modelos automáticamente si hay token/URL y no hay lista, permite elegir con `ComboBox` y guarda `conn.model`; botón `↻`; captura con mock local cargando `modelo-a/modelo-b/gpt-test` |
| T2 | S2 | Enter envía / Shift+Enter nueva línea + botón icono | inline | hecho | `consume_key(Modifiers::NONE, Enter)` antes del `TextEdit`; `Shift+Enter` conserva el salto; botón de envío dibujado con flecha (`send_icon_button`, sin texto «Enviar») y tooltip `Enviar (Enter)` |
| T3 | S3 | Estilo de chat (cabecera, tarjeta config, burbujas, input) | inline | hecho | cabecera con icono de engranaje, pill de memoria, tarjeta de conector/modelo, burbujas usuario a la derecha con tinte accent y asistente con fondo control/borde, estado vacío, input redondeado con botón accent; captura con conversación de prueba |
| T4 | S4 | i18n, docs, verificación y captura | inline | hecho | traducciones es/ru; `docs/AI.md`; `cargo fmt --all --check` OK; clippy workspace OK; `cargo test --workspace --exclude guillotine` OK; captura headless con mock de modelos y conversación |

## Log

L1 (2026-12-26): «a ver arreglemos varias cosas ya conecta y deja configurar perto no me permite cambiar el modelo desde el chat tambien quiero poder enviar con enter no con control enter y cambia el boton enviar por un icono dale un estilo mas bello al chat, ademas tiene conectada ya las herramientas de cabinet craft mcp tools y skills?».
L2 (2026-12-26): rama `feat/chat-ui` desde `main`. La pregunta sobre herramientas MCP/skills se responde en el chat: todavía no están conectadas al chat in-app (solo contexto del documento); se implementan las mejoras visuales y de modelo.
L3 (2026-12-26): implementado el selector de modelo en el chat, envío con Enter, botón de envío con icono dibujado y nuevo estilo de burbujas/tarjetas. Respuesta a la consulta sobre herramientas: el chat in-app todavía no tiene conectadas las MCP tools ni skills de CabinetCraft; solo usa el resumen del documento abierto (la integración de herramientas es la fase siguiente).
L4 (2026-12-26): verificación: `cargo fmt --all --check` OK; `cargo clippy --workspace --all-targets -- -D warnings` OK; `cargo test --workspace --exclude guillotine` OK; captura headless con config temporal, servidor mock de `/models` y conversación guardada mostrando el modelo cargado, burbujas y botón de envío.
