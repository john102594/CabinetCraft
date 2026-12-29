# Componentes 3D (electrodomésticos)

Objetivo: importar modelos 3D de electrodomésticos y componentes (horno, microondas, nevera, estufa, lavavajillas) a una biblioteca global y colocarlos en una pieza (.cabprt) o proyecto/ensamblaje (.cabprj), con sus materiales y texturas en los renders propios de CabinetCraft. Rama: fix/component-materials.

## Specs

**S1 — Formatos e importación.** Leer GLB y glTF 2.0 con mallas, nodos con traslación/rotación/escala y buffers embebidos/datos, además de OBJ; convertir a mm con Y arriba. Importar copia el archivo a ~/.config/cabinetcraft/components/ con nombre, categoría y caja lo/hi en components.json. Formatos como 3DS/FBX se convierten a GLB.

**S2 — Biblioteca y GUI.** Bibliotecas → **Componentes 3D…** lista, importa, elimina y coloca componentes; **Importar ejemplos** carga las muestras CC0 descargadas en examples/appliances (nevera, microondas, horno, lavavajillas). En una pieza se agrega como objeto de mobiliario; en un proyecto como instancia colocada en la sala; se dibuja en el viewport y en los renders, cuenta en el presupuesto y no entra en el despiece.

**S3 — Comandos y pruebas.** component.list/import/remove/add; en proyecto component.add; pruebas de parseo GLB/OBJ, biblioteca, pieza y ensamblaje; docs/ayuda actualizados; fmt/clippy/tests verdes.

**S4 — Materiales y texturas en el render propio.** Leer y conservar de GLB/glTF (y OBJ/MTL básico) materiales, texturas base, factores PBR, UVs y normales. El helper nativo `cabinetcraft-render` (CLI `render`, `renderdoc render` y vista previa Render) debe incluir electrodomésticos/componentes como objetos `Furniture` con sus colores y texturas; los viewports GUI (pieza, proyecto y vista previa) deben mostrarlos con color/textura y no en gris. `cabinetcraft render` acepta también `.cabprj`.

**S5 — Exportación y documentación.** La exportación GLB/glTF conserva materiales y texturas de los componentes (la cadena de Blender y Bloodshot los hereda sin tocar el script de Blender). Pruebas de parseo, exportación, render nativo y viewport; docs actualizadas; fmt/clippy/tests verdes.

## Tasks

| T1 | S1 | inline | hecho | model3d.rs, library::read, biblioteca design/components.rs |
| T2 | S2 | inline | hecho | Ventana Bibliotecas → Componentes 3D y colocación en pieza/ensamblaje |
| T3 | S3 | inline | hecho | Comandos, docs, muestras CC0 y tests |
| T4 | S4 | inline | hecho | 75ff4d9 — model3d.rs/library.rs: materiales, texturas, UV/normales |
| T5 | S4 | inline | hecho | ea51807 + f40d72d — render helper three-d, CLI render .cabprj y viewports GUI |
| T6 | S5 | inline | hecho | c26dda2 — gltf/GLB con materiales y texturas embebidas de componentes + test; OBJ queda con material sintético |
| T7 | S5 | inline | hecho | f728a05 — docs, render nativo/GUI/Blender verificados, fmt/clippy/tests completos verdes |

## Log

L1 (2026-12-28): «quiero poder agregar 3ds de componentes como horno, microondas, nevera, estufa, lavavajillas al proyecto o ensamblaje como lo hacemos?» y «Que formatos son los mas comunes que se consiguen en Internet de este tipo de elementos por ejemplo una nevera dos puertas LG mira y descarga algunos elementos e implementa la feature en una nueva rama».

L2 (2026-12-28): formatos más comunes relevados: GLB/glTF (web/AR, PBR embebido), FBX (intercambio/3ds Max), OBJ (universal), 3DS (librerías antiguas de muebles), STL/STEP (impresión/CAD). Se descargaron 4 muestras CC0 de Grab3D (nevera dos puertas, microondas, horno, lavavajillas) a examples/appliances/ con SOURCES.md y LICENSE-CC0.txt. Implementado lector GLB/glTF/OBJ, biblioteca global de componentes, comandos, ventana GUI, colocación en pieza y ensamblaje (instancia con snapshot de mobiliario), viewport/plan/bounds y exportación por la cadena existente de mobiliario.

L3 (2026-12-28): «Pero xq se ven grises los electrodomésticos eso hay que arreglarlo, pero no desde blender algo pasa que en cabinet como se ve el renderizado proppio de cabinet?» y «Corrígelo».

L4 (2026-12-28): diagnóstico: `model3d::read` descarta materiales/UV/normales/texturas del GLB; `library::read` y los viewports usan solo una malla plana y la dibujan gris; `design::furniture` existe pero `apps/render` solo construye paneles con `design::build` y `mesh::build`, por lo que el render nativo de una cocina no muestra los electrodomésticos; `gltf.rs`/`obj.rs` exportan todo el mobiliario con un único material gris. Se corregirá en la cadena de CabinetCraft (núcleo, helper three-d, viewports y exportadores), no en el script de Blender.

L5 (2026-12-29): implementado en rama `fix/component-materials` con commits 75ff4d9, c26dda2, ea51807, f40d72d y f728a05. `model3d` conserva primitivas, materiales PBR, texturas embebidas, UVs y normales (GLB/glTF) y MTL básico en OBJ; `library::ModelInfo` expone el modelo completo; `apps/render` dibuja `Furniture`/componentes con texturas base, metallic/roughness y vidrio transparente; CLI `render` acepta `.cabprj`; viewports GUI (pieza, proyecto y preview Render) muestran los componentes con sus texturas; `gltf`/GLB exporta materiales y texturas de componentes (Blender los hereda sin tocar el script). Verificación: cocina nativa en `/home/john1025/Documentos/Muebles/cocina-ensamblada/cocina-ensamblada-nativo.png`, preview GUI y render Blender con electrodomésticos en color; `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` y `cargo test --workspace` verdes. Pendiente: el exportador OBJ/MTL mantiene el material sintético `hardware` para componentes.
