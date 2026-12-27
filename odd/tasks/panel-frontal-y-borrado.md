# Panel frontal en hueco, borrado de piezas estructurales y cambio de método

## Specs

**S1 — Panel frontal con profundidad y medidas.**
En la herramienta «Panel frontal en un hueco»: `Referencia` permite medir la profundidad desde el frente o desde la parte trasera del hueco; `Unidad` acepta mm o %; `Profundidad` fija la posición en Z; `Ancho` y `Alto` permiten medidas personalizadas (0 = llenar el hueco); `Insertar` usa el último punto señalado. El fantasma muestra tamaño, referencia/valor de profundidad y la profundidad del hueco. Core: `fill::plan_fills` acepta `size` y `FillReference::Front/Back`, `fill::depth_range`; `panel.fill` acepta `size`, `reference: front|back`. Las dimensiones del panel también se editan directamente en Propiedades → Panel → Dimensiones (rectangulares).

**S2 — Suprimir una pieza estructural (Techo, Piso, Lateral, Zócalo, Gola…).**
Ahora funciona: convierte ese mueble en paneles independientes (como «Explode into panels») omitiendo solo la pieza seleccionada (`cabinet.explode {id, skip:[role]}` / `corner.explode` con `skip`), en un paso de undo. Las demás piezas no se borran ni cambian de posición; el mueble deja de ser paramétrico para ese bloque. Fondo, estantes, divisiones, puertas y cajones mantienen sus bajas específicas.

**S3 — Cambiar el método de fabricación de un mueble existente.**
El selector `Método` en Propiedades → Mueble sigue disponible para muebles ya creados; importa la receta de la biblioteca al proyecto si hace falta. Al cambiar a un método con perfil Gola se activa `Perfil Gola` automáticamente, y al pasar a uno sin Gola se desactiva (salvo que el cambio de gola sea explícito). Test `changing_method_of_an_existing_cabinet_applies_it`.

## Log

L1 (2026-12-27): «permite que pueda cambiar el metodo de fabricacion de un mueble ya creado».
L2 (2026-12-27): «cuando coloco un panel frontal no me deja seleccionar la posicion en la qu elo quiro poner si es con respecto al frente o a la parte trasera y tampoco me deja cambiarle las medidas al panel».
L3 (2026-12-27): «al intentar borrar una peiza como el techo no me deja con suprimir».
