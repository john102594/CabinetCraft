# Divisiones en el hueco: ubicación por eje, %, tecleo directo y reparto parejo

Objetivo: reemplazar las separaciones (márgenes) de la herramienta «hacia el hueco» por ubicación relativa al padre en el eje móvil (Y horizontal / X vertical), con unidad mm o %, tecleo directo del número sobre el fantasma y cantidad de divisiones repartidas parejas. Rama: `feat/fill-divisions`.

## Specs

**S1 — Controles de ubicación en el eje móvil.**
Para estante (horizontal) y separador (vertical) el panel deja de mostrar las cuatro separaciones (eran márgenes del panel dentro del hueco: izquierda/derecha y atrás/frente para estante; atrás/frente e inferior/superior para separador) y muestra: `Divisiones` (1…50), y con una división `Posición exacta`, `Referencia` (mueble/hueco), `Unidad` (mm/% o valor), `Altura Y` / `Posición X` y `Insertar`. El panel frontal mantiene sus separaciones.

**S2 — Porcentaje y tecleo directo sobre el fantasma.**
La posición puede darse en mm o en % del tramo de referencia (tamaño del mueble o luz del hueco menos el espesor). Con el fantasma sobre la vista frontal se puede teclear el número directamente (dígitos, coma/punto, menos, `%`): activa la posición exacta, actualiza el fantasma y Enter inserta. El fantasma muestra `Y = 50 % = 307.5 mm · Hueco: …`.

**S3 — Varias divisiones con separaciones iguales.**
Con `Divisiones > 1` se reparten N paneles en el hueco detectado con N+1 separaciones claras iguales (incluidos los extremos); el fantasma dibuja las N piezas y muestra `Divisiones: N · Separación igual: X mm · Hueco: …`. Insertar o el clic crean las N piezas en un solo paso de undo y las dejan seleccionadas.

**S4 — Core, i18n, docs, tests y verificación.**
`fill::plan_fills`, `FillUnit`, `FillExact`; `panel.fill` acepta `count` y `unit`; traducciones es/ru; tests; fmt/clippy/tests verdes.

## Log

L1 (2026-12-26): «Las opciones de separación derecha trasera frontal inf para que sirve? Mejor que ahi deje poner la ubicación con respecto al padre pero solo en el eje que se puede mover y que se pueda poner en % o en valor o directamente teclear el numero cuando tengo el fantasma, también que me deje colocar cuantas divisiones quiero agregar si son mas de 1 que las distribuya en el area disponible en separaciones iguales».
