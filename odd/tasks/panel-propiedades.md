# Panel de propiedades legible: cabecera, secciones y estado de overrides

Objetivo: hacer evidente dónde se cambia cada parámetro en `Propiedades`: cabecera con identidad y estado del objeto, separar lo editable de los datos de solo lectura y agrupar los campos editables en secciones plegables con resumen del valor actual y marcas de modificación. Rama: `feat/properties-panel` (desde `feat/parametric-layout`, no desde `main`). Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace --exclude guillotine`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — Cabecera con identidad y estado.**
Al seleccionar una pieza, `Propiedades` muestra una cabecera fija con el nombre de la pieza, la ruta en el árbol (`Proyecto › Mueble/Esquinero/Mesada/Panel › Pieza`) y chips de estado: `Solo lectura`, `Modificado` o `Heredado`; si hay selección múltiple indica cuántas piezas hay seleccionadas. Cuando hay overrides de la pieza (`part_edits`) ofrece un botón `Restablecer pieza` que ejecuta `part.clear`. Sin selección muestra la cabecera del proyecto y su editor; para herrajes muestra la cabecera de herrajes.
Cita: «Cabecera fija con identidad y estado… Arriba de todo, tipo de objeto + nombre + ubicación en el árbol… y chips de estado: `Heredado`, `Modificado`, `Solo lectura`. Si algo está sobrescrito, que se vea de entrada y haya un `Restablecer` claro.»

**S2 — Separar editar de informar.**
Los datos de solo lectura de la pieza (`Part`, `Material`, `Cut size`, `Size in project`, `Bounding box origin`, `Edge banding`, `Holes`) dejar de estar mezclados con los campos editables y pasan a un plegable `Detalles` cerrado por defecto. Los campos editables (offset, material, cantos, parámetros de mueble/panel) quedan primero y con controles de edición reales.
Cita: «Separar editar de informar. Los campos editables con aspecto de control real… la información de solo lectura agrupada abajo en un desplegable `Detalles`, no mezclada con lo que se cambia.»

**S3 — Secciones plegables con resumen y overrides.**
Los campos editables se agrupan en secciones plegables con un resumen del valor actual en el título: `Pieza` (material y canto), `Mueble` (medidas), `Esquinero`, `Mesada`, `Panel`, `Canto`, `Contorno` y `Avanzado` (prioridad y sobremedida, cerrado por defecto). Las secciones con overrides/valores no heredados llevan un punto de color; se conservan los `Restablecer` por campo existentes y se agrega el de pieza completa. Las secciones `Canto`, `Contorno`, `Avanzado` y `Detalles` arrancan cerradas; `Pieza`, `Mueble`, `Esquinero` y `Panel` arrancan abiertas. Se conservan todos los comandos actuales sin cambios en el core.
Cita: «Secciones plegables con resumen del valor actual… cada sección cerrada muestra su resumen (`Material: Blanco 15 · Canto: PVC 0.4`)… Las secciones con overrides o valores no heredados llevan un punto de color y botón de restablecer por campo y por sección. `Avanzado` queda colapsado por defecto.»

**S4 — Compatibilidad, i18n y verificación.**
No cambian formatos ni comandos del core; se agregan las traducciones es/ru de los textos nuevos; se actualiza la documentación de la GUI si corresponde; `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace --exclude guillotine` en verde, más captura headless del panel con una pieza seleccionada.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Cabecera de propiedades con título, ruta, chips de estado y botón Restablecer pieza | inline | hecho | `property_header` + `property_chip` en `main.rs`; ruta `Proyecto › Mueble/Esquinero/Mesada/Panel › Pieza`; chips `Heredado`/`Modificado`/`Solo lectura`; `Restablecer pieza` ejecuta `part.clear`; cabecera de proyecto y de herrajes |
| T2 | S2 | Mover datos de solo lectura a plegable `Detalles` cerrado por defecto | inline | hecho | `CollapsingHeader` `Detalles` (`id_salt("prop_details")`, `default_open(false)`) con `Part`, `Material`, `Cut size`, `Size in project`, `Bounding box origin`, `Edge banding` y `Holes`; los campos editables quedan arriba |
| T3 | S3 | Secciones plegables con resúmenes, punto de modificación y `Avanzado` cerrado | inline | hecho | `Pieza` (abierta, punto `●` si hay overrides), `Mueble`/`Esquinero`/`Mesada`/`Panel` (abiertas, resumen de medidas), `Canto` y `Contorno` (cerradas, resumen del valor actual), `Prioridad y sobremedida` (cerrada, punto si hay joint/oversize explícito); se conservan los reset por campo |
| T4 | S4 | Traducciones es/ru, docs, tests, fmt/clippy y captura de verificación | inline | hecho | traducciones `Read-only`, `Modified`, `Inherited`, `Reset part`, `Details`, `Priority and oversize` en es/ru; `docs/ARCHITECTURE.md`; fmt/clippy/tests verdes (81 GUI, 248 core, 13 assistant); captura headless con `isla-1200.cabprt --select 5` mostrando cabecera, chip `Heredado`, `Detalles` cerrado, `Pieza · Taupe alto brillo · PVC 0.4` y `Mueble · 1200×900×400 mm` |

## Log

L1 (2026-12-26): «Sale» (aprobación del primer corte propuesto: cabecera con estado, separar editable de solo lectura y secciones colapsables con resumen y resaltado de overrides).
L2 (2026-12-26): rama `feat/properties-panel` desde `feat/parametric-layout`. Implementación en `apps/gui/src/main.rs` sobre `properties_panel`, sin tocar el core.
L3 (2026-12-26): implementado el primer corte en `properties_panel`: cabecera con identidad, breadcrumb y chips de estado; `Detalles` plegable con datos de solo lectura; secciones plegables con resumen y punto de modificación (`Pieza`, `Mueble`/`Esquinero`/`Mesada`/`Panel`, `Canto`, `Contorno`, `Prioridad y sobremedida`); botón `Restablecer pieza` (`part.clear`); `Canto`, `Contorno`, `Prioridad y sobremedida` y `Detalles` arrancan cerrados. Sin cambios en el core.
L4 (2026-12-26): verificación: `cargo fmt --all --check` OK; `cargo clippy --workspace --all-targets -- -D warnings` OK; `cargo test --workspace --exclude guillotine` OK (81 GUI, 248 core, 13 assistant, resto OK). Captura headless con `isla-1200.cabprt --select 5` confirma la nueva jerarquía del panel.
