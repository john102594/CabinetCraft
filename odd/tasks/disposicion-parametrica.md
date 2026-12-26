# Disposición paramétrica de la GUI: árbol y propiedades a la izquierda, herramientas horizontales

Objetivo: reordenar la interfaz del editor de muebles para que el trabajo paramétrico se apoye en el árbol del modelo y las propiedades, con las herramientas en una barra horizontal de iconos. Rama: `feat/parametric-layout` (desde `feat/ai-assistant`, no desde `main`). Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace --exclude guillotine`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — Sin panel izquierdo de herramientas ni proyecto separado.**
El layout por defecto deja de tener la columna izquierda con las paletas "Tools" y "Project". El panel "Project" desaparece como panel independiente y su contenido (nombre del proyecto, materiales, cantos y demás propiedades del proyecto) pasa a mostrarse dentro de "Properties" cuando no hay nada seleccionado.
Cita: «quitar el menu de la izquierda y mover el menu de propiedades hacia la izq … la parte que dice proyecto eso no debería existir eso debería hacer parte de las propiedades».

**S2 — Herramientas como menú horizontal de iconos.**
Las herramientas de edición (módulos, paneles/frentes en hueco, herrajes, modificación de selección, comprobaciones y scripts) se muestran en una barra horizontal debajo de las pestañas superiores, con el icono de cada herramienta, tooltips y estado activo; los parámetros de la herramienta activa aparecen debajo de la fila de iconos cuando corresponde. La barra se ve en el editor de muebles y se oculta en la página de inicio y en documentos auxiliares (proyecto, dibujo, render).
Cita: «las herramientas dejarlas como un menu horizontal donde este el icono de cada cada herramienta».

**S3 — Quitar el panel de líneas guía.**
El panel "Guide lines" desaparece del layout y del menú Ver; la herramienta de líneas guía por atajo (G) y los comandos de guías del core se conservan sin el panel dedicado.
Cita: «también quitaría líneas guía».

**S4 — Árbol y propiedades al 50 % a la izquierda.**
La columna izquierda contiene la vista de árbol ("Model structure") arriba y "Properties" abajo, divididas al 50 % con un split vertical redimensionable (`SplitSize::Ratio(0.5)`), con ancho inicial fijo razonable (380 px). El panel "Hardware" (biblioteca de herrajes) queda accesible como entrada oculta del stack de propiedades para no perder el acceso desde Insertar/Herramientas. El centro conserva las vistas 3D/Piezas/Corte y el chat IA sigue como panel derecho.
Cita: «dividiría 50% la vista de árbol y la de propiedsdes, al final todo se hace con eso por que el aoft es parametrico».

**S5 — Compatibilidad, documentación y verificación.**
No cambian formatos ni comandos del core; atajos, menús y accesos existentes siguen funcionando (el menú Modificar ya no necesita abrir el panel Herramientas). Se actualiza la documentación de arquitectura/GUI si corresponde. `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace --exclude guillotine` en verde, más captura headless de la nueva disposición.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S1, S4 | Nuevo `default_layout`, quitar `Pane::Tools`/`Pane::Project`/`Pane::Guides`, split vertical 50 % árbol/propiedades a la izquierda y biblioteca oculta | inline | hecho | `default_layout` con split horizontal 380 px y split vertical `Ratio(0.5)`; `default_layout_puts_tree_and_properties_half_and_half_on_the_left` |
| T2 | S2 | Barra horizontal de iconos de herramientas en `tools.rs`, parámetros de herramienta activa y llamada desde la barra superior | inline | hecho | `tools_bar` con `icons::button` (26 px), grupos separados, tooltips, parámetros debajo; visible solo en editor de muebles; test de tooltips actualizado y en verde |
| T3 | S1 | Fusionar `project_panel` dentro de `properties_panel` cuando no hay selección | inline | hecho | `properties_panel` llama `project_panel` si `selected()` es `None` o no hay partes construidas; captura headless muestra Proyecto dentro de Propiedades |
| T4 | S3 | Quitar el panel de líneas guía (`guides_panel`, campos de formulario) y la entrada del menú Ver; conservar atajo/comandos | inline | hecho | eliminados `Pane::Guides`, `guides_panel`, `guide_form`, `guide_clear_ask` y el ítem «Guide lines…» del menú Ver; `toggle_guides` y comandos `guide.*` intactos |
| T5 | S5 | Ajustar menús (`chrome.rs`), atajo/`--tab`, docs, tests, fmt/clippy y captura de verificación | inline | hecho | `--tab project` abre `Properties`; menú Modificar sin `show_pane(Tools)`; `icons::tool`/`caption` eliminados sin código muerto; docs/ARCHITECTURE; fmt/clippy/tests verdes (81 tests GUI, 248 core, 13 assistant); captura headless de la nueva disposición |

## Log

L1 (2026-12-26): «Como reordenamos los otros menús? Ejemplo quitar el menu de la izquierda y mover el menu de propiedades hacia la izq, las herramientas dejarlas como un menu horizontal donde este el icono de cada cada herramienta, la parte que dice proyecto eso no debería existir eso debería hacer parte de las propiedades, también quitaría líneas guía dividiría 50% la vista de árbol y la de propiedsdes, al final todo se hace con eso por que el aoft es parametrico».
L2 (2026-12-26): rama `feat/parametric-layout` desde `feat/ai-assistant`; se interpreta "dividiría 50%" como split vertical 50/50 en la columna izquierda entre árbol y propiedades, con la vista 3D/Piezas/Corte al centro y el chat IA a la derecha.
L3 (2026-12-26): implementado el reordenamiento: layout por defecto con columna izquierda 380 px dividida 50/50 entre `Model structure` y `Properties`; `Project` fusionado en `Properties` cuando no hay selección; herramientas en barra horizontal de iconos debajo de las pestañas (parámetros de la herramienta activa debajo); eliminado el panel y el menú de líneas guía (se conserva el atajo G); centro 3D/Piezas/Corte y chat IA a la derecha sin cambios. Tests y clippy verdes.
L4 (2026-12-26): verificación: `cargo fmt --all --check` OK; `cargo clippy --workspace --all-targets -- -D warnings` OK; `cargo test --workspace --exclude guillotine` OK (81 GUI, 248 core, 13 assistant, resto OK). Captura headless con `isla-1200.cabprt` confirma árbol arriba, propiedades/proyecto abajo, barra de iconos horizontal, 3D al centro y Chat IA a la derecha.
