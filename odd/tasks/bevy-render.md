# Render nativo Bevy y vista 3D realista

Objetivo: hacer que el renderizado nativo de CabinetCraft use Bevy y agregar una vista 3D realista interactiva abierta desde un botón "3D realista". Rama: feat/bevy-render. Runner: cargo test --workspace.

## Specs

**S1 — Render nativo con Bevy.** El helper `cabinetcraft-render` y `cabinetcraft render` deben renderizar PNG con el motor Bevy (sin three-d/OpenGL): aceptar `.cabprt`, `.dcraft` y `.cabprj`, conservar materiales/texturas/componentes/room del GLB exportado por el núcleo, respetar `--width`, `--height`, `--view`, `--front`, `--detail`, `--target`, `--zoom`, `--ss`, `--open-doors`, `--open-drawers`, `--exposure`, `--white-balance`, `--safe-frame`, `--orthographic`, `--no-shadows`, `--no-ceiling`, y escribir el PNG en `-o` con la salida de diagnóstico (parts/triangles/materials/textures/bounds) en stderr.

**S2 — Vista 3D realista interactiva.** El helper acepta `--viewer` con un `.cabprt`/`.cabprj` y abre una ventana Bevy titulada "CabinetCraft · 3D realista" con la escena realista (PBR, sombras, reflejos, antialiasing) y cámara orbital interactiva: arrastrar izquierdo orbita, rueda acerca/aleja, derecho/medio desplaza, R reinicia el encuadre; cerrar la ventana termina el proceso limpiamente.

**S3 — Botón "3D realista" en la GUI.** La barra superior de CabinetCraft muestra un botón llamado exactamente "3D realista" que abre la vista Bevy para el documento activo (pieza o proyecto): guarda cambios pendientes o usa una fuente temporal para documentos sin guardar/BAZIS; informa estado o error sin bloquear el viewport wgpu existente. El adaptador CLI expone `cabinetcraft_cli::render::open_realistic_view`.

**S4 — Pruebas y documentación.** Tests unitarios para parser de flags del helper, opciones del adaptador CLI, cálculo de cámara/encuadre y exportación de escena; `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace` verdes; documentar el render Bevy y el botón en docs/RENDERING.md, docs/help.en.md, docs/help.es.md y ayuda CLI; verificar un render PNG real y la apertura del visor.

## Tasks

| T1 | S1 | inline | hecho | apps/render: Bevy headless PNG, GLB del núcleo, cámara/encuadre, staging y post (verificado con kitchen.dcraft y cocina-realista.cabprj) |
| T2 | S2 | inline | hecho | apps/render: --viewer con ventana "CabinetCraft · 3D realista", órbita/pan/zoom/R; launch verificado sin errores |
| T3 | S3 | inline | hecho | apps/cli/src/render.rs open_realistic_view + botón "3D realista" en la barra superior GUI + i18n |
| T4 | S4 | inline | hecho | tests unitarios render/CLI, docs RENDERING/help/README/CLI, clippy y tests workspace verdes |

## Log

L1 (2026-12-29): «Me gusta como incrustamos bevy en nuestra app de cabinet y hacemos que el renderizado nativo sea con este, además crear una vista 3D adicional que se renderice con el motor de bevy y lo abra al dar click en un botón llamado 3D realista»
L2 (2026-12-29): decisión de arquitectura: mantener el helper en proceso separado (como ya hacía el render nativo y documenta ARCHITECTURE/RENDERING) para no compartir event loop entre egui/wgpu y Bevy. `apps/render` reemplaza three-d por Bevy 0.20 (features mínimas 3D + winit/x11/wayland + png/jpeg + mouse/keyboard). El render PNG exporta el Scene del núcleo a un GLB temporal y usa un render target Rgba16Float off-screen sin ventana; el visor usa la misma preparación con ventana interactiva.
L3 (2026-12-29): implementado S1-S3. Verificado render headless: `examples/kitchen/kitchen.dcraft` (800x500) y `cocina-ensamblada-realista.cabprj` (1280x800, partes 109, triángulos 416995, materiales 56, texturas 11). Verificado lanzamiento de `--viewer` (ventana creada, sin errores; timeout de prueba la cerró). `cargo clippy --workspace --all-targets -- -D warnings` verde. `cargo test --workspace` verde (todas las suites). `cargo fmt --all --check` verde. Docs actualizadas (RENDERING, help.en/es, README, arquitectura SVG). Verificación GUI: captura de la app abierta con el proyecto realista confirmó el botón "3D realista" visible en la barra superior (/tmp/opencode/gui-button.png).

L4 (2026-12-29): commits de la rama: 4cd8738 (apps/render Bevy + visor), 4401136 (adaptador CLI + botón GUI/i18n), 4e0a589 (docs). Verificación final: cargo fmt --all --check, cargo clippy --workspace --all-targets -- -D warnings y cargo test --workspace verdes; captura GUI con botón 3D realista confirmada; render Bevy de pieza y de la cocina realista confirmado.
