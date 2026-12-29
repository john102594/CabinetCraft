# Cotas conductoras por eje

Objetivo: reemplazar la posición relativa por esquinas por una lista clara de cotas por eje sobre paneles libres, con alta, edición y borrado explícitos. Rama: `feat/driving-dimensions`.

## Specs

**S1 — Comandos.** `panel.dimension {panel, axis, edge?, reference, reference_edge?, offset?}` crea o reemplaza la cota de un borde del panel contra un borde de otra pieza (sin offset, conserva la posición actual). `panel.dimension.remove {panel, axis, edge?}` borra esa cota. `panel.anchor`/`panel.anchor.clear` siguen disponibles.

**S2 — UI de cotas.** Propiedades → Panel muestra **Cotas**: una fila por vínculo con Eje, Borde de la pieza, referencia (selector de piezas), borde de referencia, Distancia en mm y botón Quitar; botones **+ Agregar cota** y **Quitar todas**. Desaparece la selección confusa de esquina de referencia.

**S3 — Tests y docs.** Tests de alta/edición/borrado y movimiento al cambiar la distancia; ayuda/MCP actualizados; fmt/clippy/tests verdes.

## Tasks

| T1 | S1 | inline | hecho | Comandos panel.dimension |
| T2 | S2 | inline | hecho | Sección Cotas en Propiedades |
| T3 | S3 | inline | hecho | Tests y docs |

## Log

L1 (2026-12-28): «esto del tema de la esquina de referencia no esta funcionando muy bien por que no es tan facil de saber donde que presionar vamos a impelmentar lo de las cotas mejor ademas una vez le asigno un panel copmo referencia no me deja quitarselo».

L2 (2026-12-28): implementado. `panel.dimension` crea/reemplaza una cota por borde y eje (sin offset conserva la posición actual) y `panel.dimension.remove` la borra; `panel.anchor.clear` sigue disponible. En Propiedades → Panel, la sección **Cotas** muestra una fila por vínculo con selector de eje, borde de la pieza, pieza de referencia, borde de referencia, distancia en mm y botón Quitar, más **+ Agregar cota** y **Quitar todas**; se retiró la selección de esquina de referencia.

L3 (2026-12-28): «no me gusta que pusiste las cotas aqui @pasted-image-1.png eso no es asi debe ser una herramienta de cota inteligente en la que yo acoto la posicion contra un punto de ref obviamente solo en 1 eje a la vez por ejemplo yo acotaria el borde del lateral izquierdo contra la posicion en y de una divison importante que me permita acotarlo en mm o en %». Se quita la sección Cotas de Propiedades. Nueva herramienta **Cota inteligente** en la barra: eje X/Y/Z, unidad mm o %, clic en el panel libre y en la pieza/punto de referencia (con ajuste a vértices), bordes bajo/alto, valor, Aplicar cota / Quitar cota / Quitar todas / Reiniciar selección; las cotas se dibujan en las vistas y se atenúan los anclajes automáticos de panel.fill. panel.dimension admite percent (porcentaje del tamaño de la pieza de referencia en ese eje, medido desde el borde de referencia hacia el opuesto) y las cotas guardan dimension: true.
