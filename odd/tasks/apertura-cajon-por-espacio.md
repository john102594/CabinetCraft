# Modo de apertura por espacio de cajones (gola, manija, pomo, push)

## Specs

**S1 — Apertura por pila de cajones.**
Cada `DrawerSpace` tiene `opening: Option<HandleKind>` (`none|bar|knob|gola` en JSON; omitido = como el mueble). En Propiedades → Mueble cada espacio muestra un selector **Apertura**: **Como el mueble**, **Perfil Gola**, **Manija**, **Pomo**, **Push (sin tirador)**. El selector **Apertura** del mueble (antes «Tirador», arreglada su visibilidad para cajones en espacios) sigue definiendo puertas y espacios que heredan.

**S2 — Geometría coherente.**
El layout, las cajas de cajón, las guías, las tiras Gola y los tiradores usan el modo resuelto de cada pila: una pila Gola usa la separación y el perfil Gola del método sin tiradores; una pila con manija/pomo recibe su tirador aunque el mueble sea Gola; push no lleva ninguno. Las puertas conservan el modo del mueble.

## Log

L1 (2026-12-27): «Y también uno puede seleccionar el modo de apertura del cajon ejemplo gola?».
