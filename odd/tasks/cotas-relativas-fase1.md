# Cotas relativas — Fase 1

Objetivo: ubicar estantes, divisiones y paneles por referencias relativas (borde superior/derecho, caras por eje de otra pieza) sin la herramienta visual todavía. Rama: `feat/relative-dimensions`.

## Specs

**S1 — Estante y separador en el hueco.** Las referencias de posición exacta suman **Desde tapa superior** (horizontal) y **Desde lateral derecho** (vertical), con la misma lógica mm/% que la referencia al mueble: la cara superior del estante o la cara derecha de la división quedan a esa distancia del borde exterior correspondiente. `panel.fill` acepta `reference: "top"|"right"`.

**S2 — Estantes y divisiones paramétricos.** Un estante del mueble puede medirse desde arriba (`Shelf.top_gap` en mm): su cara superior queda a esa distancia del borde superior del mueble y se recalcula al cambiar la altura. Una división puede medirse desde la derecha (`partition_from_right`): su cara derecha queda a esa distancia del borde derecho y se recalcula al cambiar el ancho. La UI de Propiedades → Mueble permite elegir Desde piso/techo y Desde izquierda/derecha; comandos `shelf.add/set` y `partition.add/set` aceptan la referencia.

**S3 — Posición relativa de paneles por borde.** `panel.anchor` acepta `edges?: [low|high;3]` para anclar por eje el borde inferior o superior del panel, y `Posición relativa` en Propiedades → Panel permite elegir por eje si se ancla al borde bajo o alto y el desplazamiento. Ejemplo: cara superior del estante a 70 mm de la cara inferior de la tapa superior.

**S4 — Tests y docs.** Tests de `reference top/right`, estante desde techo, división desde derecha, anclaje por borde y persistencia; ayuda/MCP actualizados; fmt/clippy/tests verdes.

## Tasks

| T1 | S1 | inline | pendiente | Referencias top/right en fill y herramienta |
| T2 | S2 | inline | pendiente | Estantes/divisiones paramétricos relativos |
| T3 | S3 | inline | pendiente | Anclaje por borde en paneles libres |
| T4 | S4 | inline | pendiente | Tests y docs |

## Log

L1 (2026-12-28): el usuario aprueba implementar la Fase 1 de cotas relativas: referencias desde borde superior/derecho y anclaje por borde de paneles.
