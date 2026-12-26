# Conectores de IA: token visible, borrado claro y selector de modelos

Objetivo: corregir la experiencia de configuración de conectores IA para que al agregar uno quede claro que hay que cargar el token, sea evidente cómo eliminarlo y se puedan elegir modelos del proveedor en vez de escribir el identificador a ciegas. Rama: `fix/ai-connectors` (desde `main`, no se trabaja directo sobre `main`). Runner: `cargo test --workspace --exclude guillotine`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — Al agregar un conector se pide el token.**
Al agregar un preset en Ajustes de IA, el editor del conector queda seleccionado y enfocado en el campo `API token`, con un aviso visible (`Falta el token de API` / `Pegá tu token para activar este conector`) mientras el token esté vacío en conectores remotos. Los conectores locales (`localhost`, `127.0.0.1`, `[::1]`, `0.0.0.0`) no exigen token. El panel de chat avisa si el conector activo no tiene token y el envío se bloquea con un mensaje que abre Ajustes de IA y enfoca el token.
Cita: «deja poner el conector pero no me pide ni api key ni nada».

**S2 — Selector de modelos del proveedor.**
El crate `cabinetcraft-assistant` expone `chat::list_models` (GET `/models`, con auth OpenAI-compatible o Anthropic y el header de sesión cuando corresponde; para OpenCode Go usa `https://opencode.ai/inference/go/v1/models`) y parsea listas `{data:[{id}]}`, `{models:[…]}` o arrays. En el editor del conector hay un botón `Cargar modelos` / `Actualizar modelos`; al perder foco el token con valor no vacío se cargan automáticamente. Los modelos cargados se eligen desde un desplegable `Modelo` (además del campo manual); los errores del proveedor se muestran claros y el último listado se conserva por conector.
Cita: «tampoco me deja escoger modelos».

**S3 — Borrar conector visible y confirmado.**
Cada fila de la lista de conectores tiene un botón `×` con tooltip `Eliminar conector`; el editor muestra además un botón `Eliminar conector` visible arriba. Ambos piden confirmación en línea (`¿Eliminar este conector?` + `Eliminar` / `Cancelar`) y al confirmar lo quitan, guardan la configuración y pasan la selección/activo a otro conector si hacía falta.
Cita: «si quiero borrar uno como hago?».

**S4 — Ventana usable, i18n y pruebas.**
La ventana de Ajustes de IA tiene scroll vertical y tamaño inicial más cómodo para que ningún campo/botón quede cortado; textos nuevos traducidos a es/ru; tests de `list_models` (endpoint OpenCode Go, parseo y error HTTP), `Connector::missing_token` y verificación fmt/clippy/tests + captura de la ventana de ajustes con un conector agregado.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | `missing_token`/local en `Connector`, aviso y foco del token al agregar preset y al enviar sin token | inline | hecho | `Connector::is_local`/`missing_token` + test `remote_connectors_need_a_token_but_local_ones_do_not`; aviso naranja en editor y en chat; foco al campo `assistant_api_key`; envío bloqueado con mensaje que abre Ajustes |
| T2 | S2 | `list_models` en `chat.rs` + selector/recarga de modelos en Ajustes | inline | hecho | `chat::list_models` con `models_endpoint` para OpenCode Go; tests `models_endpoint_uses_the_opencode_go_root` y `list_models_parses_the_provider_list`; botón `Cargar modelos` / `Actualizar modelos`, recarga al perder foco el token y desplegable `Modelos` con scroll |
| T3 | S3 | Botones de borrado visibles en lista y editor con confirmación | inline | hecho | `×` por fila en la lista + `Remove connector` en la cabecera del editor; confirmación inline `Remove this connector?`; al borrar se actualiza la selección y el activo |
| T4 | S4 | Scroll/ventana, i18n, docs, tests y verificación + fix de rescalado | inline | hecho | ventana 880×620 con `ScrollArea` vertical, columnas de ancho fijo (235 px izquierda) y presets inline (sin ComboBox popup que se expanda al soltar el resize); traducciones es/ru; docs/AI.md; fmt/clippy/tests verdes; captura de Ajustes de IA con aviso de token y presets visibles |

## Log

L1 (2026-12-26): «hay un erro con el conector de modelos ia deja poner el conector pero no me pide ni api key ni nada y si quiero borrar uno como hago? tampoco me deja escoger modelos».
L2 (2026-12-26): rama `fix/ai-connectors` desde `main`; se implementa el arreglo completo de la ventana de Ajustes de IA y del envío del chat.
L3 (2026-12-26): implementado: aviso/foco de token, bloqueo de envío sin token, selector de modelos con `list_models`, borrado visible con confirmación, y modal con scroll y presets inline de ancho fijo para evitar el salto de vista al soltar el rescalado.
L4 (2026-12-26): verificación: `cargo fmt --all --check` OK; `cargo clippy --workspace --all-targets -- -D warnings` OK; `cargo test --workspace --exclude guillotine` OK (incluye tests nuevos de `list_models` y token); captura headless con `--ai-settings` y config temporal mostrando el modal con el aviso `Missing API token for this connector`, el campo `API token`, `Load models`, `Remove connector` y los presets inline.
