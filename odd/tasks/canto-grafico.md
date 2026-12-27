# Selector de canto gráfico y ajustes plegados

Objetivo: hacer el selector de canto menos verboso y más gráfico: diagrama del panel con bordes clicables (gruesos/coloreados si llevan canto), botones cortos Todos/Ninguno y Recorte/Sobrante plegados bajo `Ajustes de corte`. Rama: `feat/graphical-edge-selector`.

## Specs

**S1 — Diagrama de canto.** Para paneles rectangulares se dibuja un rectángulo del panel: los lados con canto se ven gruesos en color madera, los demás finos en gris; el lado bajo el puntero se resalta y un clic alterna el canto. Al centro muestra `n/4`; tooltip por lado (`Borde inferior/izquierdo/superior/derecho`). Para contornos no rectangulares quedan botones numerados por segmento con tooltip `Borde N`. Botones compactos `Todos` y `Ninguno`.

**S2 — Menos texto en ajustes.** `Recorte` y `Sobrante` pasan a un plegable `Ajustes de corte` cerrado por defecto, con nombres claros: `Descontar espesor` (el bruto se reduce por el espesor del canto: la medida es la final) y `Sobrante para lijar` (mm extra para enrasar el canto; 0 = corte exacto). Se aplican solos a los lados que ya tienen canto.

**S3 — i18n y verificación.** Nuevas claves es/ru; fmt, clippy y tests verdes; captura de verificación.

## Log

L1 (2026-12-27): «Hagamoslo menos verboso y mas grafico que es recorte y robrante?».
