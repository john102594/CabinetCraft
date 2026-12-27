# Propósito de solo lectura y sentido de la veta con toggle

Objetivo: dejar de exponer `Propósito` como campo editable (es el rol derivado de la pieza: carcasa, puerta, frente de cajón, etc.) y reemplazar el selector de `Textura` por `Sentido de la veta` con dos botones-icono toggle (horizontal / vertical). Rama: `feat/properties-purpose-grain`.

## Specs

**S1 — Propósito informativo.** El desplegable `Propósito` desaparece del editor del panel; el rol (`kind`) se muestra solo como dato de lectura en `Detalles`. El modelo y los comandos conservan `kind` para scripts/MCP.

**S2 — Sentido de la veta.** La propiedad `Textura` pasa a llamarse `Sentido de la veta`; se elige con dos botones toggle con icono (`Icon::GrainH`/`Icon::GrainV`): veta horizontal o vertical, sin opción «sin dirección» en la UI. Los paneles con textura `Default` heredada muestran el sentido según su lado mayor y se fijan al elegir uno.

**S3 — i18n, tests y verificación.** Traducciones es/ru; fmt, clippy y tests verdes.

## Log

L1 (2026-12-27): «Pero eso de propósito no tiene sentido que sea configurable no? Y en textura cámbialo a sentido de la veta y solamente uno selecciona si es vertical o horizontal ojalá la selección sea con un boton toggle con el icono».
