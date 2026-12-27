# Cajón: fondo entre laterales o por debajo y profundidad del método

Objetivo: configurar desde el método de fabricación cómo se arma el fondo del cajón (entre los laterales o por debajo de la caja) y su profundidad, con override desde las propiedades del cajón. Rama: `feat/drawer-method`.

## Specs

**S1 — Fondo configurable.** El método de fabricación define cómo se coloca el fondo del cajón: `inside` (por defecto; fondo cortado a la medida interior entre los cuatro frentes de la caja, como hasta ahora) o `under` (fondo cortado a la medida exterior de la caja y colocado por debajo de los cuatro tableros). Con `under` el despeje `drawer.bottom` se mide desde la cara inferior del fondo y la caja se eleva lo necesario para que el fondo no choque con el piso del hueco. El editor de métodos ofrece el selector **Fondo del cajón**.

**S2 — Profundidad en el método y override en el cajón.** `DrawerRule.depth` es la profundidad de caja del método en mm (0 = automático). El override por mueble `drawer_depth` gana sobre el método; si ambos faltan, se usa la profundidad interior del mueble menos 10 mm redondeada hacia abajo a múltiplos de 50 mm. El editor de métodos agrega **Profundidad del cajón** y, al seleccionar un cajón o su grupo en el árbol, Propiedades muestra **Profundidad del cajón** para cambiarla en el mueble.

**S3 — Validación, tests y docs.** `method.add`/`method.set` rechazan profundidad negativa o no finita; tests de geometría del fondo entre laterales y por debajo, profundidad del método y override del mueble; docs de ayuda actualizadas.

## Tasks

| T1 | S1 | inline | hecho | Fondo `inside`/`under` en `DrawerRule`; geometría y despeje en `design/mod.rs`; selector en el editor de métodos |
| T2 | S2 | inline | hecho | `DrawerRule.depth`, override `cabinet.drawer_depth`, campo en método y en Propiedades → Cajones |
| T3 | S3 | inline | hecho | `method.add` valida profundidad; tests de fondo/profundidad/override; ayuda y MCP actualizados |

## Log

L1 (2026-12-27): «osea cuando te digo es que el fondo puede ir metido dentro de los laterales del cajon y no por debajo, ademas deberia poder cambiar, si quiero poder tambien configurar la profundidad del cajon pero desde el metodo de fabricacion sin embargo tambien lo pueda modificar desde la propiedad del cajon como tal cuando selecicono el gp de cajon».

L2 (2026-12-27): implementado. `DrawerBottom::{Inside,Under}` (`inside` por defecto, `under` corta el fondo a la medida exterior y lo apoya debajo de la caja descontando su espesor del despeje inferior). `DrawerRule.depth` (0 = automático) y `Cabinet.drawer_depth` con prioridad sobre el método. Editor de métodos con **Fondo del cajón** y **Profundidad del cajón**; al seleccionar un cajón o el grupo **Cajones**, Propiedades → **Cajones** → **Profundidad del cajón** edita el override del mueble. Tests `method_drawer_depth_and_under_bottom_build_the_box` y `method_drawer_depth_cannot_be_negative`; fmt/clippy/tests en verificación.
