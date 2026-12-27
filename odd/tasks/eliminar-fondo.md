# Eliminar el fondo con Suprimir y alcance de las bajas

Objetivo: permitir eliminar el panel de fondo de un mueble (o esquinero) con Suprimir, sin tocar estantes, divisiones ni el resto de piezas, y dejar clara la política de dependencias al borrar. Rama: `fix/delete-back-panel`.

## Specs

**S1 — Fondo eliminable.** Con el Fondo seleccionado, Suprimir ejecuta `cabinet.set {back: null, back_groove: null}` (o `corner.set {back: null}` en esquinero), en un paso de undo; el resto de las piezas quedan intactas.

**S2 — Piezas de estructura.** Laterales, piso/suelo, techo, zócalo y golas siguen siendo partes generadas por los parámetros del mueble: Suprimir las rechaza con un mensaje que indica cambiar los parámetros o usar «Explode into panels». No hay borrado en cascada: las piezas independientes (estantes, divisiones, paneles agregados, puertas/cajones) se borran de a una y las demás no se eliminan aunque queden sin apoyo.

**S3 — Tests y verificación.** Test `deleting_the_back_panel_clears_it_and_keeps_the_other_parts`; fmt/clippy/tests verdes.

## Log

L1 (2026-12-27): «al intentar eliminar el fondo con suprimir no lo hace, además que pasa si elimino una pieza como el suelo y los estantes y montantes internos dependían de esa pieza también se eliminan las que están debajo?».
