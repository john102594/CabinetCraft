# Perfiles: biblioteca y guardar desde panel libre

Objetivo: guardar el contorno de un panel libre como perfil extruido en la biblioteca global, con vista previa de prisma 3D, como base para insertarlos luego en muebles. Rama: `feat/profiles-library`.

## Specs

**S1 — Biblioteca de perfiles.** `~/.config/cabinetcraft/profiles.json` guarda perfiles con nombre, nota, contorno 2D normalizado al origen (caja mínima en 0,0), espesor del panel, material y color opcional. Comandos `profile.add` (desde panel libre o datos), `profile.list` y `profile.remove`.

**S2 — Guardar desde panel libre.** En Propiedades → Panel, un botón **Guardar como perfil…** abre un diálogo con nombre, nota, vista previa 3D del prisma extruido y Guardar; al guardar, el perfil queda en la biblioteca global.

**S3 — Biblioteca y vista previa.** Bibliotecas → **Perfiles…** lista los perfiles guardados, muestra la vista previa 3D del prisma seleccionado y permite eliminarlos.

**S4 — Tests y docs.** Test de guardado normalizado, persistencia y comandos; documentación MCP/ayuda; fmt/clippy/tests verdes.

## Tasks

| T1 | S1 | inline | hecho | Módulo `profiles` en core, comandos y persistencia |
| T2 | S2 | inline | hecho | Diálogo Guardar como perfil con vista previa |
| T3 | S3 | inline | hecho | Ventana Perfiles en Bibliotecas |
| T4 | S4 | inline | hecho | Tests y docs |

## Log

L1 (2026-12-28): el usuario aprueba arrancar con «dibujar el perfil con paneles libres en el área de trabajo y usar “Guardar como perfil...”, tomando el contorno/espesor y llevando el pivote al origen; se previsualiza como prisma extruido en 3D y se guarda en la biblioteca».

L2 (2026-12-28): implementado. `design::profiles` guarda `profiles.json` con contorno 2D normalizado al origen, espesor, material y color; comandos `profile.add/list/remove`. En la GUI, Propiedades → Panel → **Guardar como perfil…** abre el diálogo con vista previa 3D (prisma extruido, arrastrable) y Bibliotecas → **Perfiles…** lista, previsualiza y elimina. Las piezas extruidas todavía no se insertan en muebles (fase siguiente).

L3 (2026-12-28): se agrega el modo de creación de perfiles desde cero: Bibliotecas → Perfiles… → **Nuevo perfil…** abre un editor con cuadrícula 2D para dibujar la sección cerrada por clics (puntos redondeados a 1 mm, quitar último/borrar), nombre, nota, espesor, material opcional, vista previa del prisma extruido y **Guardar perfil** en la biblioteca global. Se quita el submenú deshabilitado Bibliotecas → Sub-métodos hasta que exista el editor de ensamblajes. Se traducen al español las etiquetas pendientes del editor de métodos de fabricación (prioridad de paneles, extras de puerta, caja de cajón, perfil Gola y listón trasero).
