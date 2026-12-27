# Cajón: fondo entre laterales o por debajo y profundidad del método

Objetivo: configurar desde el método de fabricación cómo se arma el fondo del cajón (entre los laterales o por debajo de la caja) y su profundidad, con override desde las propiedades del cajón. Rama: `feat/drawer-method`.

## Specs

**S1 — Fondo configurable.** El método de fabricación define cómo se coloca el fondo del cajón: `inside` (por defecto; fondo cortado a la medida interior entre los cuatro frentes de la caja, como hasta ahora) o `under` (fondo cortado a la medida exterior de la caja y colocado por debajo de los cuatro tableros). Con `under` el despeje `drawer.bottom` se mide desde la cara inferior del fondo y la caja se eleva lo necesario para que el fondo no choque con el piso del hueco. El editor de métodos ofrece el selector **Fondo del cajón**.

**S2 — Profundidad en el método y override en el cajón.** `DrawerRule.depth` es la profundidad de caja del método en mm (0 = automático). El override por mueble `drawer_depth` gana sobre el método; si ambos faltan, se usa la profundidad interior del mueble menos 10 mm redondeada hacia abajo a múltiplos de 50 mm. El editor de métodos agrega **Profundidad del cajón** y, al seleccionar un cajón o su grupo en el árbol, Propiedades muestra **Profundidad del cajón** para cambiarla en el mueble.

**S3 — Validación, tests y docs.** `method.add`/`method.set` rechazan profundidad negativa o no finita; tests de geometría del fondo entre laterales y por debajo, profundidad del método y override del mueble; docs de ayuda actualizadas.

## Tasks

| T1 | S1 | inline | pendiente | Fondo del cajón configurable en core y editor de métodos |
| T2 | S2 | inline | pendiente | Profundidad en el método y en las propiedades del cajón |
| T3 | S3 | inline | pendiente | Validación, tests y documentación |

## Log

L1 (2026-12-27): «osea cuando te digo es que el fondo puede ir metido dentro de los laterales del cajon y no por debajo, ademas deberia poder cambiar, si quiero poder tambien configurar la profundidad del cajon pero desde el metodo de fabricacion sin embargo tambien lo pueda modificar desde la propiedad del cajon como tal cuando selecicono el gp de cajon».
