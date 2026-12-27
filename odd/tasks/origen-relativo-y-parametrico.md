# Origen frontal del mueble, piezas paramétricas y ubicación relativa

Objetivo: que el 0,0,0 del mueble sea la esquina inferior izquierda delantera; que estantes y divisiones insertados en un mueble paramétrico sigan sus medidas y los de al lado; y que una pieza pueda ubicarse relativa a otra con un desplazamiento. Rama: `feat/reference-origin`.

## Specs

**S1 — Origen frontal.** `Cabinet.position` es la esquina inferior izquierda delantera del mueble (el cuerpo queda hacia Z negativa, con el frente en Z=0). Los proyectos guardados con el formato anterior se migran para conservar su geometría; formato nuevo `dowel-craft/3`. Las piezas derivadas (patas, montajes, puertas, cajones, corredizas, vistas y rellenos) usan el origen frontal.

**S2 — Estantes y divisiones paramétricos.** En un mueble paramétrico, las herramientas de estante y separador en un hueco agregan un estante o una división del mueble (no un panel libre): al cambiar las medidas del mueble o mover una división, los estantes y divisiones se recalculan. En un bloque explotado o mueble libre siguen como paneles libres dentro de su árbol.

**S3 — Ubicación relativa.** Una pieza (panel libre o dentro de un mueble) puede anclarse a otra pieza con un desplazamiento en mm (por ejemplo a 70 mm de la tapa superior) y conserva esa relación al mover o cambiar de tamaño la referencia. El enlace se guarda en el proyecto y se edita en Propiedades.

**S4 — Tests y docs.** Tests de migración, geometría con origen frontal, estantes/divisiones paramétricos y enlaces relativos; documentación actualizada; fmt/clippy/tests verdes.

## Tasks

| T1 | S1 | inline | hecho | Origen frontal, `Cabinet::back_origin`, migración `dowel-craft/3`, tests actualizados |
| T2 | S2 | inline | hecho | Paneles de `panel.fill` anclados a los bordes del hueco: siguen estantes, divisiones y medidas del mueble |
| T3 | S3 | inline | hecho | `PanelAnchor`, comando `panel.anchor`/`panel.anchor.clear` y editor **Posición relativa** en Propiedades → Panel |
| T4 | S4 | inline | hecho | Tests de anclajes, migración y origen; docs/ayuda/MCP actualizados |

## Log

L1 (2026-12-27): «dale implementalos, no solo la division verticla la horizongtal tambien si mopdifico la medida del mueble o si depende de una vertical el tamaño cambvie la mover la vertical, tambien quiero poder posicionar una pieza usando ubicacion relativa por ejemplo no solo con recpecto al 0 del mueble si quiero posicionarlo a 70mm de la tapa sup quisiera poder tener esa posibilidad , si no rompas nada as lo que necesites».

L2 (2026-12-27): implementado. `Cabinet.position` es la esquina frontal izquierda inferior y `Cabinet::back_origin()` conserva el origen constructivo interno; formato `dowel-craft/3` migra los archivos viejos sumando la profundidad en Z. `panel.fill` guarda `PanelAnchor` por cada borde vinculado y `apply_panel_anchors` los aplica en cada build (también encadena referencias). `panel.anchor` ancla un panel libre a otra pieza; Propiedades → Panel muestra **Posición relativa** (referencia, esquina y desplazamientos X/Y/Z) o **Quitar vínculo** si el vínculo viene del hueco.
