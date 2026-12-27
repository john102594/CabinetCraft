# Nombres de piezas y canto por lado para todos los elementos

Objetivo: que las piezas agregadas tengan nombres con sentido de mueble en la lista de corte (Estante / División en vez de Horizontal / Vertical) y que todos los elementos editables tengan la opción de cambiar el canto y elegir qué lados lo llevan. Rama: `feat/panel-names-edges`.

## Specs

**S1 — Nombres con sentido.**
`panel.add`/`panel.fill` sin nombre usan `Shelf`/Estante para horizontales y `Partition`/División para verticales (como las piezas generadas del mueble); los frontales mantienen `Front {id}`/Frente {id}. Cita: «en lugar de horizontal llámese estante y en vez de vertical división… para cuando pase a la lista de corte tengan sentido así como los principales se llaman suelo techo y laterales».

**S2 — Canto visible y por lados en todos los elementos.**
Toda pieza editable muestra la sección `Canto` abierta por defecto (paneles libres, piezas dentro de muebles, puertas/cajones agregados y piezas generadas del mueble): selector de canto (proyecto o biblioteca, importa con `edge.use`), `Trim`, `allowance`, casillas `Borde inferior / izquierdo / superior / derecho` para contornos rectangulares (o una casilla por segmento `Borde N` en contornos generales) y botones `Todos los bordes` / `Quitar de todos`. Cambiar el canto o sus ajustes actualiza los lados que ya lo llevan; tocar una casilla aplica el canto elegido a esos lados. Cita: «Tampoco veo la opción de cambiarle el canto y seleccionar que lados llevan canto todos los elementos deberían tener esa opción».

## Log

L1 (2026-12-27): «Quiero que los nombres de esos paneles tengan nombre con sentido…» y «Tampoco veo la opción de cambiarle el canto y seleccionar que lados llevan canto…».
