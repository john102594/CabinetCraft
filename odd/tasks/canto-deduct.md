# Descontar espesor definido en el canto y sin sobrante

Objetivo: mover la decisión de descontar el espesor de la pieza a la definición del canto (se elige al crear/editar el canto) y quitar el “Sobrante para lijar” de la interfaz. Rama: `feat/edge-deduct-definition`.

## Specs

**S1 — El canto define si descuenta.** `EdgeMaterial` gana `deduct: Option<bool>` con `deducts()`: si está definido manda; si falta (archivos viejos) mantiene el criterio anterior (`thickness >= 2.0`). Se elige con la casilla `Descontar de la pieza` al crear un canto en el proyecto, al editar la tarjeta del canto y en la biblioteca de cantos (`Bibliotecas`). Cambiar `deduct` actualiza las piezas guardadas y las generadas usan el valor al construir.

**S2 — Sin sobrante en la UI.** Se eliminan los ajustes de corte por pieza (Recorte/Sobrante) del panel de propiedades; las piezas usan el canto tal cual. El campo `allowance` queda solo por compatibilidad en el formato/API (valor 0 por defecto en la UI).

**S3 — Compatibilidad, tests y verificación.** Carga sincroniza `Edge.clip` de paneles libres con la definición; `part.set` sin `clip` usa el canto; `panel.edge` sin `clip` idem; test `edge_banding_deduct_setting_controls_blank`; fmt/clippy/tests verdes.

## Log

L1 (2026-12-27): «cuando uno crea el canto debe según el canto que uno crea seleccionar si debe de descontarlo de la pieza o no y lo del Sobrante a lijar no lo veo necesario Eso sí lo quitaría».
