# Método de fabricación predeterminado para muebles nuevos

## Specs

**S1 — Método predeterminado en la biblioteca.**
La ventana «Métodos de fabricación» tiene un selector «Predeterminado para muebles nuevos»; se guarda como `default` en `methods.json` (`methods::save_with_default`). Sin marca, un método llamado «Estándar»/«Standard» (sin distinguir mayúsculas) hace de predeterminado (`methods::default_name`). Comando `method.default {name|null}` y `method.list` devuelve `{methods, default}`.

**S2 — Muebles nuevos toman el predeterminado.**
Al crear un mueble, muro o esquinero sin elegir método (ventana «Nuevo mueble», asistente «Nuevo → Pieza», `design`, MCP `command`, comandos del chat), se rellena `method` con el predeterminado antes de ejecutar; `cabinet.add` copia el método al proyecto. En el diálogo se puede elegir «—» para no usar ninguno (`method: null`); un método explícito manda. El resto de comandos y `Session::execute` no cambian.

## Log

L1 (2026-12-27): «por que si configure metodo de fabricacio nesgtandar donde top and bottom son prioritarios al crear muebles nuevos no lo toma?».
Evidencia: `~/.config/cabinetcraft/methods.json` tiene «Estándar» con `priority: top-bottom`, pero `cabinet.add` no recibía `method` (la ventana «Nuevo mueble» y el asistente «Nuevo → Pieza» lo dejaban vacío), así que aplicaba `Priority::Sides` por defecto.
