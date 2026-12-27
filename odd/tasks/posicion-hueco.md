# Posicionamiento exacto en el hueco (horizontales y verticales)

Objetivo: al insertar divisiones horizontales o verticales con la herramienta «hacia el hueco», mostrar la coordenada exacta y el hueco detectado, y permitir fijar la posición numéricamente antes de insertar. Rama: `feat/fill-position`.

## Specs

**S1 — Fantasma con coordenada y hueco.**
El fantasma de la vista frontal muestra la coordenada del eje de colocación relativa a la esquina del mueble (`Y = … mm` para horizontal, `X = … mm` para vertical) y el rango del hueco detectado (`Hueco: low–high mm`); las piezas que actúan como límites del hueco se resaltan en la vista.

**S2 — Posición exacta antes de insertar.**
En los parámetros de la herramienta, para horizontal/vertical: casilla `Posición exacta`, selector de `Referencia` (`Desde base/lateral del mueble` o `Desde fondo/borde del hueco`), campo `Altura Y` / `Posición X` y botón `Insertar`. El fantasma salta a la coordenada exacta; el clic libre sigue funcionando y la pieza insertada queda seleccionada con su posición visible en Propiedades. La coordenada debe caer dentro del hueco detectado (error claro si no).

**S3 — Core, i18n, tests y verificación.**
`fill::fill_positioned`, `fill::opening_range`, `fill::boundaries`; `panel.fill` acepta `coordinate` y `reference`; traducciones es/ru; tests del core; fmt/clippy/tests verdes.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Coordenada, hueco y límites resaltados en el fantasma | inline | hecho | `viewport.rs` `fill_ghost` + `fill::boundaries/opening_range` |
| T2 | S2 | Modo exacto con referencia, campo numérico y botón Insertar | inline | hecho | `FillTool` (`exact/reference/value`), `tools.rs` `fill_params`, `fill_at`, selección automática |
| T3 | S3 | Core, i18n, tests y verificación | inline | hecho | `fill.rs`, `commands.rs`, es/ru, test `fill_exact_position_uses_cabinet_or_opening_reference`, fmt/clippy/tests |

## Log

L1 (2026-12-26): «como podemos hacer para que el posicionamiento de esas piezas sea mas fácil…»; usuario elige implementar 1 (medidas exactas y referencia en el fantasma) y 2 (entrada numérica antes de insertar).
L2 (2026-12-26): al capturar los pasos con la app se detectó que el fantasma se pintaba antes de la imagen 3D y quedaba tapado por el render; se movió el dibujo a `draw_fill_overlay` después de `ui.painter().image` y se mantiene solo la detección del clic en `fill_ghost`. Se agregaron flags de captura `--fill-exact`, `--fill-reference`, `--fill-hover` y `--fill-apply` (modo `--screenshot`), con `fill_preview` solo para capturas.
