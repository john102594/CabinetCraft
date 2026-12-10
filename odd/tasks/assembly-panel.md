# Ensamblaje: alta con vista alámbrica, propiedades y arrastre con conexiones

Objetivo: en el módulo de ensamblaje (`.cabprj`) el alta de modelos pasa a un panel izquierdo (archivo o base de plantillas) con vista alámbrica, las propiedades van a un panel derecho (dimensiones principales y posición) y el arrastre en el 3D engancha contra el lateral más cercano de otro mueble.
Rama: `feat/assembly-ui` en el worktree `../CabinetCraft-assembly-ui` (el árbol principal lo está usando otra sesión). Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings`.

## Specs

**S1 — Alta de modelos en el panel izquierdo, reemplazando la vista actual.**
El panel izquierdo de la pestaña Instances permite agregar un modelo desde archivo (`.cabprt`, `.dcraft`, `.cabprj`) o desde la base de plantillas (partlib), con búsqueda por nombre. Reemplaza la vista de agregar modelos que tiene hoy el módulo: desaparecen el botón «Add part…» de la pestaña Instances y el botón «Add to project» de la pestaña Library; la pestaña Library queda solo para gestionar la base (raíces, reindexar, miniaturas) y el alta vive únicamente en el panel izquierdo. Cita del usuario: «el agregar modelos este en el menu a mano izquierda y me permita seleccionarlo desde archivo o desde la bd de plantillas» y «El de lanizq reemplaza la vista de agregar modelos que tiene actualmente este modulo».
Aceptación: con la pestaña Instances abierta se agrega un mueble desde archivo y otro desde la lista de plantillas, y no queda ningún otro botón de alta en el módulo.
Supuesto: la pestaña Library se queda como gestión de la base; el alta no se duplica.

**S2 — Vista previa alámbrica dentro del panel izquierdo.**
Al hacer clic sobre un archivo elegido o una plantilla de la lista, el panel izquierdo muestra el modelo en vista alámbrica (aristas, sin texturas ni render) usando el mismo espacio del panel. Cita: «al hacer click sobre el modelo o plantilla tenga una vista previa del modelo no con texturas ni render si no con vista alambrica, esa vista previa puede quedar dentro del mismo.menu de la izquierda».
Aceptación: la vista dibuja las cajas de las piezas del modelo, encuadradas y sin recortes, y se actualiza al cambiar de candidato; un archivo ilegible muestra el error en el panel y no rompe la app.

**S3 — Panel derecho de propiedades.**
El panel derecho muestra las propiedades del mueble seleccionado: dimensiones principales (ancho, alto, profundidad con «Aplicar dimensiones») y posición (X, Y, Z con «Mover»), además de lo que ya existe (materiales, unir, matriz, duplicar, quitar). Cita: «el menu de la derecha debe ir el de propiedades en donde configuro las dimensiones principales, y la posicion».
Aceptación: cambiar la posición Y mueve el mueble a esa altura; los campos muestran los valores actuales del mueble seleccionado.

**S4 — Arrastre en el 3D con asistente de conexiones.**
Arrastrar un mueble seleccionado en el 3D lo mueve y, cuando su lateral queda a menos del umbral de otra instancia con solape vertical, el movimiento se engancha al contacto exacto y el 3D resalta la arista compartida con el nombre del mueble vecino. Cita: «también debo poder mover los muebles simplemente arrastrando en el 3D con un asistente de conexiones con aristas cercanas».
Aceptación: dos muebles quedan a tope (separación 0) al soltar cerca; el resalte nombra el vecino y el lado; sin vecino cerca el arrastre sigue libre y la rejilla de 10 mm sigue funcionando.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1 | Exponer la carga de piezas de un archivo o plantilla para la vista previa (reutilizar `job::open` + `design::build`, sin mutar el documento) | inline | hecho | `wire_boxes` en project.rs |
| T2 | S1,S2 | Pestaña Instances: panel izquierdo con Archivo/Plantillas, búsqueda, preview alámbrico y lista de instancias; retirar los botones de alta viejos | inline | hecho | `models`, `pick_candidate`, `add_candidate`; Library sin «Add to project» |
| T3 | S3 | Panel derecho con propiedades y posición X/Y/Z | inline | hecho | `properties` en Panel::right; Y agregada |
| T4 | S4 | `connect.rs`: snapping lateral puro con tests (solape vertical, umbral, eje más cercano) | inline | hecho | 4 tests en `connect::tests` |
| T5 | S4 | Viewport: enganche durante el arrastre y resalte de la arista compartida | inline | hecho | `snap_contact`, `connect_fit`, overlay en `show` |
| T6 | S1-S4 | i18n (es.tsv), nombres únicos para la accesibilidad y capturas | inline | parcial | es.tsv al día; instancias con id y plantillas con carpeta cuando repiten nombre (patrón de 7bbdd8e); falta la captura (pantalla bloqueada) |

## Log

L1 (2026-12-09): «Quiero mejorar el modulo de ensamblaje primero quiero que el agregar modelos este en el menu a mano izquierda y me permita seleccionarlo desde archivo o desde la bd de plantillas, y que al hacer click sobre el modelo o plantilla tenga una vista previa del modelo no con texturas ni render si no con vista alambrica, esa vista previa puede quedar dentro del mismo.menu de la izquierda, el menu de la derecha debe ir el de propiedades en donde configuro las dimensiones principales, y la posicion, también debo poder mover los.muebles simplemente arrastrando en el 3D con un asistente de conexiones con aristas cercanas»
L2 (2026-12-09): «El de lanizq reemplaza la vista de agregar modelos que tiene actualmente este modulo» — el panel izquierdo sustituye el alta actual; no se suman dos entradas.
L3 (2026-12-09): worktree propio porque el árbol principal tiene cambios sin commitear de otra sesión (`crates/dowel/src/document.rs`).
L4 (2026-12-09): implementado T1-T5. `connect.rs` (snap lateral, 4 tests), viewport con `snap_contact` y resalte de la arista, panel izquierdo con archivo/plantillas/preview y panel derecho con Y. `cargo test -p cabinetcraft`: 76 + 1 verdes; `cargo clippy -p cabinetcraft --all-targets -- -D warnings` limpio.
L5 (2026-12-09): la captura de verificación quedó pendiente: `--screenshot` no completa con la pantalla bloqueada (sin frame del compositor). Se verifica cuando el usuario desbloquee y abra el proyecto.
L6 (2026-12-10): rebase sobre main 39ce7a6 (conflicto solo en es.tsv, resuelto conservando «Update from source ({})»). Se aplicó el patrón de 7bbdd8e: la fila de instancia lleva su id y una plantilla con nombre repetido lleva la carpeta, para que el árbol de accesibilidad no tenga botones homónimos.
