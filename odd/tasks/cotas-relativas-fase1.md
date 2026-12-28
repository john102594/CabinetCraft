# Cotas relativas — Fase 1

Objetivo: ubicar estantes, divisiones y paneles por referencias relativas (borde superior/derecho, caras por eje de otra pieza) sin la herramienta visual todavía. Rama: `feat/relative-dimensions`.

## Specs

**S1 — Estante y separador en el hueco.** Las referencias de posición exacta suman **Desde tapa superior** (horizontal) y **Desde lateral derecho** (vertical), con la misma lógica mm/% que la referencia al mueble: la cara superior del estante o la cara derecha de la división quedan a esa distancia del borde exterior correspondiente. `panel.fill` acepta `reference: "top"|"right"`.

**S2 — Estantes y divisiones paramétricos.** Un estante del mueble puede medirse desde arriba (`Shelf.top_gap` en mm): su cara superior queda a esa distancia del borde superior del mueble y se recalcula al cambiar la altura. Una división puede medirse desde la derecha (`partition_from_right`): su cara derecha queda a esa distancia del borde derecho y se recalcula al cambiar el ancho. La UI de Propiedades → Mueble permite elegir Desde piso/techo y Desde izquierda/derecha; comandos `shelf.add/set` y `partition.add/set` aceptan la referencia.

**S3 — Posición relativa de paneles por borde.** `panel.anchor` acepta `edges?: [low|high;3]` para anclar por eje el borde inferior o superior del panel, y `Posición relativa` en Propiedades → Panel permite elegir por eje si se ancla al borde bajo o alto y el desplazamiento. Ejemplo: cara superior del estante a 70 mm de la cara inferior de la tapa superior.

**S4 — Tests y docs.** Tests de `reference top/right`, estante desde techo, división desde derecha, anclaje por borde y persistencia; ayuda/MCP actualizados; fmt/clippy/tests verdes.

## Tasks

| T1 | S1 | inline | hecho | `FillReference::{Top,Right}`, parser y selector en la herramienta |
| T2 | S2 | inline | hecho | `Shelf.top_gap`, `Cabinet.partitions_from_right`, UI y comandos `from` |
| T3 | S3 | inline | hecho | `panel.anchor edges` y selector de borde por eje en Posición relativa |
| T4 | S4 | inline | hecho | Tests top/right, estante desde techo, división desde derecha, anclaje por borde; docs y MCP |

## Log

L1 (2026-12-28): el usuario aprueba implementar la Fase 1 de cotas relativas: referencias desde borde superior/derecho y anclaje por borde de paneles.

L2 (2026-12-28): implementado. `FillReference::Top`/`Right` miden desde el borde exterior a la cara superior del estante o derecha de la división; `Shelf.top_gap` y `Cabinet.partitions_from_right` guardan referencias relativas que se recalculan al cambiar alto/ancho; `panel.anchor` acepta `edges` y la UI muestra borde bajo/alto por eje.
