# Método de fabricación al crear, actualizar al cambiarlo y cambiarlo en propiedades

## Specs

**S1 — Elegir el método al crear muebles.**
El asistente «Nuevo → Pieza» tiene un selector `Método` para muebles y esquineros (métodos de la biblioteca; `—` = ninguno), con el predeterminado de la biblioteca preseleccionado. La ventana «Nuevo mueble» mantiene su selector. Un mueble/esquinero nuevo con un método con perfil Gola arranca sin tiradores (`gola = true`) salvo que `gola` se indique explícitamente.

**S2 — Avisar y actualizar al cambiar un método de la biblioteca.**
Al pulsar «Guardar biblioteca», si un método cuyas reglas cambiaron está aplicado a muebles o esquineros del documento abierto y la copia del proyecto no coincide con la nueva versión, se muestra un diálogo «Método modificado en la biblioteca» con la lista de métodos y muebles afectados y las opciones «Actualizar muebles» / «Mantener como está». Actualizar ejecuta `method.apply` por método (reemplaza la copia del proyecto y sincroniza `gola` si el perfil se agregó o quitó), deshacible con Ctrl+Z.

**S3 — Cambiar el método desde las propiedades.**
Propiedades → Mueble → Método ya permite cambiar el método de un mueble; se agrega el mismo selector en Propiedades → Mueble esquinero → Método. `corner.set {method}` sincroniza `gola` con el método elegido salvo que `gola` se indique explícitamente. `method.use`/`method.apply` mantienen en paso el perfil Gola de los muebles que seguían el ajuste anterior.

## Log

L1 (2026-12-27): «permiteme al crear nuevos muebles seleccionar el metodo de fabricacion, ademas si cambio algo en el metodo de fabricacion que me pregunte si deseo actualizarlo en el mueble que lo tiene aplicado ademas poder cambiar el metodo de fabricacion desde las propiedades».
