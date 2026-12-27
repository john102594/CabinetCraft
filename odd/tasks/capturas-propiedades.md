# Capturas de propiedades completas (flags de screenshot)

Objetivo: poder fotografiar todas las secciones de Propiedades de una pieza en modo `--screenshot` sin depender de scroll manual. Rama: `feat/props-screenshot-flags`.

## Specs

- `--expand-props`: abre Detalles, Prioridad y sobremedida y Contorno.
- `--show-details`, `--show-priority`, `--show-contour`: abren solo esa sección.
- `--collapse-part`: deja plegada la sección Pieza para que entren los parámetros del Mueble.
- `--props-tall`: achica la estructura y agranda el panel de Propiedades.
- `--props-scroll N`: desplaza el panel de Propiedades N px para capturar la parte baja.
- `--window-size W,H`: tamaño de ventana de la captura.

## Log

L1 (2026-12-27): «Falta ver el resto de parámetros prioridad sobre medida y los demas».
