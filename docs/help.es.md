# Cómo usar CabinetCraft

CabinetCraft diseña muebles de armario: armarios, cocinas, cómodas y estanterías. A partir del modelo calcula las piezas, el despiece de planchas, la especificación y los planos. Los archivos de Bazis-Mebelshchik (.b3d, .fr3d) se pueden abrir y guardar.

## La ventana

- **Arriba** — la barra de iconos (nuevo, abrir, guardar, deshacer, exportar, análisis) y los menús “Bibliotecas”, “Archivo”, “Editar”, “Ver”, “Insertar”, “Modificar”, “Herramientas”, “Ayuda”.
- **Izquierda** — la paleta “Herramientas” (lo que se puede crear y cómo cambiarlo), “Proyecto” (materiales y cantos), “Herrajes” (biblioteca de modelos por carpetas).
- **Centro** — “3D”, con el botón “4 ventanas”: frontal, izquierda, superior y 3D a la vez (cada una con transparencia y otros modos; el botón de la esquina maximiza una ventana), “Piezas” (tabla), “Despiece” (mapas de planchas).
- **Derecha** — “Estructura del modelo” (de qué consta el elemento) y “Propiedades” de la selección.
- **Abajo** — una sugerencia sobre qué hacer a continuación. Pasa el cursor sobre un icono y la misma línea indica qué hace.

## Tu primer mueble en 5 pasos

1. **Material.** “Proyecto” → el botón “➕ Nuevo material”: nombre (por ejemplo, “Aglomerado 16”), espesor, tamaño de plancha → “Añadir material”. No se pueden crear módulos sin un material. Añade también allí el canto.
2. **Mueble.** “Herramientas” → “Módulos” → el icono de mueble de suelo abre la ventana **“Nuevo mueble”**: ancho, alto, profundidad, zócalo (ninguno, un tablero o patas) y su altura, el número de puertas y estantes (espaciados uniformemente), materiales del cuerpo, puertas y panel trasero, canto. “Crear” lo coloca a la derecha de los demás, ya seleccionado; todo se puede cambiar después a la derecha en “Propiedades”.
3. **Estantes y separadores.** El icono de estante (o separador) en “Paneles y frentes en un hueco” → la vista 3D gira para mirar de frente, el futuro estante y su tamaño siguen al ratón → haz clic dentro de un hueco. El estante se coloca entre las piezas más cercanas. Los espacios se ajustan debajo de la paleta. Esc sale de la herramienta.
4. **Puertas y cajones** — lo mismo: el icono de puerta o de cajones → haz clic en un hueco. Las bisagras, las guías y su taladrado se añaden automáticamente.
5. **Resultado.** “Piezas” — la lista con tamaños y cantos; “Despiece” — mapas de planchas. “Archivo → Exportar” — mapas de despiece (HTML, PDF), proyecto de BAZIS-Cutting (XML), especificación y presupuesto (CSV), planos, modelo .b3d, un modelo 3D OBJ para visualización (Blender, 3ds Max, SketchUp Pro; junto a él se escribe un archivo de material .mtl, tamaños en mm).
6. **Coste y peso.** Configura el “precio” de un material — **por m² o por plancha**, lo que resulte más cómodo (el selector de al lado; al cambiarlo se convierte el número según el área de la plancha, y el presupuesto cuenta lo mismo) y el “peso” (kg por 1 m² — el peso de una plancha dividido entre su área), el precio por metro de un canto y el “Precio por pieza” de una fijación en la herramienta “Fijaciones”. El total “Coste … peso … kg” se muestra bajo el nombre del proyecto; los detalles están en el presupuesto (CSV): columnas “Precio”, “Suma”, “Peso” y una línea “Total”.

## Ratón y teclas

- **3D:** arrastrar con el botón izquierdo rota, arrastrar con el derecho desplaza, la rueda hace zoom (aleja hasta que el modelo ocupa una décima parte de la ventana). Haz clic en una pieza para seleccionarla; **haz clic otra vez en el mismo punto** para tomar la pieza que hay detrás (y así sucesivamente en ciclo) — así se llega a un estante detrás de una puerta o al panel trasero; Ctrl+clic añade a la selección. **Arrastra una pieza seleccionada** para moverla a lo largo de X, Y o Z (el eje que siga el ratón) en mm enteros; el desplazamiento se muestra en la esquina.
- **Frontal, izquierda, superior** (teclas 1–3 o “4 ventanas”): un panel libre seleccionado tiene manejadores naranjas — arrástralos para redimensionar; los bordes se ajustan a los vecinos y a las líneas guía; la vista frontal escribe el ancho y el alto de los muebles. Ya no hay una “Vista frontal” separada: todo está en 3D.
- **Abrir puertas y cajones** (el botón encima de 3D junto a “Puertas y frentes” o **O**): las puertas giran sobre sus bisagras (~95°), los cajones se deslizan hacia fuera con sus cajas. Si algo choca —por ejemplo, una puerta contra un mueble vecino más profundo— ambas piezas se vuelven rojas. El proyecto no cambia; pulsa otra vez para cerrar. El lado de la bisagra proviene de los modelos de bisagra; una puerta doble abre hacia fuera; si no, hacia la izquierda. Mientras los frentes están abiertos, los clics no seleccionan piezas. Los frentes orientados hacia delante se abren; el choque se determina por las cajas envolventes de las piezas (con un pequeño margen).
- **Taladrado en 3D:** cada orificio es un cilindro rojo de su diámetro y profundidad (un confirmat — ⌀8 a través del lateral y ⌀5 en el canto, una copa de bisagra — ⌀35). Las patas de mueble son una placa de ⌀60, un poste de ⌀32 y un pie de ⌀50 en el suelo.
- **Regla** (el botón en “Comprobaciones y scripts” o **M**): haz clic en el primer punto y luego en el segundo — aparecen la longitud y las diferencias a lo largo de los ejes (ΔX, ΔY, ΔZ), también en la línea de estado. Los puntos se ajustan a los vértices de las piezas (esquinas, puntos del contorno, recortes) que estén a menos de 10 píxeles; en 3D solo se puede medir entre vértices. Toma tantas medidas como quieras — todas permanecen en pantalla mientras la regla esté activa; Esc o M sale y las borra.
- **Líneas guía** (el botón en “Comprobaciones y scripts” o **G**): líneas auxiliares en todo el modelo. Funciona en 3D mirando desde el frontal, la izquierda o la superior (los botones de vista y “4 vistas”). Pasa el cursor sobre el borde de una pieza — se ilumina; **un clic captura una línea sobre él**: horizontal desde un borde horizontal, vertical desde uno vertical. La línea sigue entonces al ratón (arriba-abajo o izquierda-derecha), y se muestra el desplazamiento desde el borde “Δ”. **Escribe un número** y se sitúa a esos mm del borde hacia el ratón; `-50` — en sentido contrario; Backspace borra. Un segundo clic o Enter la coloca y la herramienta se desactiva: G de nuevo para la siguiente. Si no se ha escrito nada, la línea se ajusta a los bordes de pieza a menos de 10 píxeles. Un panel extraído a una ventana vuelve con **“Ver → Devolver los paneles a su sitio”**, que lo distribuye todo como al principio. Todas las líneas están en el panel **“Líneas guía”** (a la derecha, bajo “Estructura del modelo”, o “Ver → Líneas guía…”): una línea nueva por número a lo largo de X, Y o Z; cada línea tiene un **ojo** (ocultar: no se dibuja y nada se ajusta a ella, pero permanece en el proyecto), su posición como número y × (eliminar); “Ocultar todo”, “Mostrar todo”, “Eliminar todas las líneas guía” (con confirmación). Clic derecho en una pieza → “Línea guía en el borde” coloca una en el borde izquierdo, derecho, inferior, superior, trasero o frontal de la selección. Mientras la herramienta está activa, una línea colocada se puede arrastrar con el ratón; un **clic derecho** o Esc cancela; si se suelta sobre otra línea, se fusiona con ella. Los manejadores de tamaño (3D desde el frontal, la izquierda o la superior y “4 vistas”) se ajustan a las líneas guía. Las líneas se muestran discontinuas en toda la ventana donde se ven de canto: en 3D mirando desde el frontal, la izquierda o la superior; una vista 3D girada las oculta. Las líneas guía se guardan en el proyecto, también las ocultas.
- **Marco:** Shift+arrastrar en un espacio vacío (3D y “4 ventanas”) selecciona las piezas que quedan completamente dentro del marco; Ctrl+Shift añade a la selección.
- **Clic derecho** en una pieza — menú: eliminar, agrupar en bloque, explotar, “Seleccionar el mismo material”, borrar selección.
- **Sustituir un material o un canto:** “Proyecto” → el botón “…” en la esquina de un material (canto) → “Sustituir por” (“Eliminar” también está ahí). Con una selección — solo en los objetos seleccionados; si no, en todo el proyecto: muebles, puertas, paneles traseros, encimeras, paneles libres. Las puertas y cajones colocados en un hueco son objetos aparte: selecciónalos también. Si el nuevo material tiene otro espesor, los muebles se recalculan solos mientras que los paneles libres cambian de espesor en el sitio — ejecuta “Análisis del modelo”.
- **1, 2, 3, 4** ajustan la cámara 3D: frontal, izquierda, superior, axonométrica; **5** hace zoom para ajustar. **Ctrl+1…4** cambian la pestaña: 3D, frontal, piezas, despiece. **Alt+1…5** cambian la visualización 3D: sólido, líneas ocultas finas, alámbrico, transparente, texturizado. Todas las teclas de acceso rápido se cambian en “Editar → Ajustes…”: haz clic en una combinación y pulsa una nueva. **Del** elimina la selección. **Esc** sale de una herramienta o borra la selección. **Ctrl+Z / Ctrl+Y** deshacer / rehacer. **Ctrl+S** guarda. **Enter** aplica mover, rotar, etc.
- Los campos numéricos aceptan expresiones: `600-4`, `(800-36)/2`. Los campos de mueble también aceptan sus medidas por letra: **W** ancho, **H** alto, **D** profundidad, **P** zócalo, **T** espesor del material; por ejemplo, un separador central es `(W-T)/2` (las letras rusas Ш, В, Г, Ц, Т son alias). Un panel libre tiene **L** (longitud), **W**, **T**. La fórmula se convierte en número al instante. Arrastra un campo hacia la izquierda o la derecha para cambiarlo.

## Ranuras

- **Panel trasero en ranuras.** Propiedades del mueble → “Panel trasero en ranuras” (se muestra cuando el mueble tiene panel trasero). Los laterales, la base y la parte superior llevan una ranura 1 mm más ancha que el panel trasero, de 8 mm de profundidad, a 16 mm del borde trasero; el panel trasero entra 7 mm en cada una. Los estantes y separadores se detienen delante de ella. El desplazamiento, la profundidad y el ancho de la ranura son ajustables (un ancho vacío significa “panel trasero + 1 mm”; en una ranura más ancha, el panel trasero queda en el centro).
- **Zócalo sobre patas.** Propiedades del mueble → “Zócalo sobre patas” (se muestra cuando el zócalo es mayor que 0). En lugar del tablero de zócalo, bajo la base se colocan patas regulables de la altura del zócalo, a 50 mm de los bordes: 4, o 6 en un mueble de más de 1000 mm de ancho. Los paneles laterales se apoyan en las patas. Las patas se muestran en 3D y pasan al presupuesto; al hacer clic en una pata se selecciona su mueble. La tira de zócalo de clip aún no está implementada; los muebles de esquina no tienen patas.
- **Una ranura en un panel libre.** Propiedades del panel → “Contorno” → “Ranura”: ajusta el ancho, la profundidad, el desplazamiento desde el borde y la cara, y luego haz clic en un borde recto — la ranura recorre toda su longitud. Debajo está la lista de ranuras con un botón “eliminar”.
- Las ranuras se muestran en los planos y en “Paneles para producción” y se conservan en `.b3d`. El XML de BAZIS-Raskroy todavía no las recibe.

## Proyectos, texturas, cuadrícula

- **Varios proyectos.** Cada proyecto es una pestaña bajo el menú. “+” o “Nuevo” abre una pestaña nueva; abrir un archivo también. “*” después del nombre indica cambios sin guardar; al cerrar la pestaña o toda la ventana se pregunta por cada proyecto sin guardar: guardar, no guardar o cancelar (la ventana permanece abierta).
- **Textura del material.** “Proyecto” → “Elegir…” en un material (o en el formulario de nuevo material): una biblioteca de imágenes por carpetas con vistas previas y búsqueda. Añade tus carpetas con “+ Añadir carpeta…”. “por artículo” encuentra la imagen de Baltlaminat por el artículo del material. Se ve en el modo 3D “Texturizado”.
- **La cuadrícula** en 3D es infinita y su espaciado aumenta al alejar el zoom. Se alterna con F7 o con el icono de cuadrícula en la esquina inferior derecha; el espaciado y las líneas principales — el engranaje o “Editar → Ajustes…”, que también tiene el idioma del programa (inglés por defecto; también español y ruso) y la **escala de la interfaz** (75–200 %: toda la ventana más grande o más pequeña). Las piezas y muebles nuevos reciben nombres en el idioma elegido.
- **Altura automática del frente de cajón:** la casilla “auto” en la lista de cajones de un mueble, o `0` / `auto` en las alturas de “Cajones en un hueco” (por ejemplo, `140 auto auto`). Los frentes automáticos comparten la altura libre (del hueco, o del frente de un mueble sin puertas) por igual en mm enteros; el resto por redondeo va al de arriba.
- **La cuadrícula 3D** está en el suelo y se traslada a una pared solo cuando miras casi a la altura del suelo (las vistas Frontal e Izquierda); al alejar el zoom pasa por 10 → 20 → 50 → 100 mm.

## Bibliotecas

- **El menú “Bibliotecas”** (el primero) abre “Material - tableros…” y “Material - cantos…” — las tablas de los tableros y cantos almacenados en este equipo; “Métodos de fabricación…” está en el mismo menú.
- **Método predeterminado para muebles nuevos.** En “Métodos de fabricación…” elige **Predeterminado para muebles nuevos**; si no marcas ninguno, se usa el método llamado “Estándar”/“Standard”. Los muebles, muros y esquineros nuevos lo toman cuando no se elige otro (un comando puede pasar `null` para no usarlo).
- **Método al crear y después.** El asistente “Nuevo” (mueble o mueble esquinero) y la ventana “Nuevo mueble” tienen el campo **Método**; después se cambia en **Propiedades → Mueble → Método** (o **Mueble esquinero → Método**). Al guardar la biblioteca de métodos tras cambiar uno usado en el proyecto abierto, se pregunta si actualizar esos muebles y esquineros a las reglas nuevas.
- **La biblioteca es global.** Se guarda en la carpeta de configuración del programa (Linux `~/.config/cabinetcraft`, Windows `%APPDATA%\cabinetcraft`; `CABINETCRAFT_CONFIG_DIR` la sobrescribe), no en un proyecto. Que falte el archivo de biblioteca simplemente significa una biblioteca vacía.
- **Un proyecto conserva las copias que usa.** Elegir un material o un canto de la biblioteca lo copia al proyecto una vez; el `.dcraft` se abre entonces igual en un equipo que no tenga biblioteca.
- **Editar la biblioteca nunca cambia un proyecto.** Cuando una copia del proyecto difiere de la biblioteca, su ficha muestra “la copia de la biblioteca difiere”: “Actualizar desde la biblioteca” sustituye la copia; “Guardar en la biblioteca” escribe la entrada del proyecto de vuelta en la biblioteca.
- **En una ventana de biblioteca:** la tabla lista las entradas, el formulario inferior edita la seleccionada (“Avanzado” muestra los campos restantes), y Nuevo, Duplicar, Eliminar y Guardar gestionan la lista; Aceptar y Cancelar cierran la ventana. Los cambios de la biblioteca se guardan en este equipo, no en un proyecto, y Ctrl+Z no los deshace.
- **Los selectores** listan primero las entradas del proyecto y luego las de la biblioteca bajo un encabezado “Biblioteca”; elige una allí y se importa al proyecto de inmediato.
- **Los proyectos antiguos** no tienen entradas de biblioteca: abre uno y pulsa “Guardar en la biblioteca” en los tableros y cantos que quieras reutilizar en proyectos nuevos.

## Estructura del modelo

- El árbol del elemento: muebles (dentro — “Cuerpo”, “Paneles traseros”, “Puertas”, “Cajones”), grupos (bloques) y paneles libres. Haz clic en una pieza para seleccionarla; en el nombre de un grupo, para seleccionar todo el grupo.
- **El ojo** en una fila oculta o muestra una pieza o todo un grupo en 3D (las piezas ocultas permanecen en la tabla de piezas y en el despiece). “Mostrar ocultos” lo devuelve todo.
- **Mover entre grupos:** arrastra la fila de una pieza, grupo o herraje hasta el nombre de otro grupo y se mueve allí (permanece donde está en el espacio). Mientras arrastras, un lugar al final de la lista lo saca al nivel superior. Las piezas de un mueble no se mueven — explota primero el mueble. Ctrl+Z lo deshace.
- **Agrupar** mete la selección en un grupo que se mueve y copia como uno solo. Haz clic derecho en un grupo para renombrarlo o desagruparlo.

## Muebles y paneles libres

Los muebles, muebles de esquina y encimeras son **plantillas**: cambia el ancho y todas las piezas se recalculan. Para editar una pieza de una plantilla (recorte, redondeo, tamaño propio), selecciónala y pulsa “Explotar” — la plantilla se convierte en un conjunto de paneles libres.

Un panel libre **se dibuja con dos esquinas**: el icono “Panel libre” → la vista 3D mira desde el frontal, la izquierda o la superior → haz clic en la primera esquina y luego en la opuesta (las esquinas de las piezas atraen al ratón; si no, milímetros enteros). Desde el frontal es un panel frontal; desde la superior, uno horizontal; desde la izquierda, uno vertical; su espesor es el del material elegido debajo de la paleta. Clic derecho o Esc cancela. Un panel se puede mover, rotar, copiar como matriz y reflejar. Su contorno se edita en “Propiedades”: redondeos y chaflanes de esquina, recortes.

## Herrajes y fijaciones

- **Fijaciones** (confirmats, cierres de leva, espigas, soportes de estante, “Minifix + espiga” — un cierre de leva con una espiga al lado): el icono “Fijaciones” → elige el tipo debajo de la paleta → selecciona un mueble (o varios paneles libres con Ctrl) → “Aplicar a la selección”. Aparecen orificios con coordenadas en ambas piezas de cada unión. Para los cierres de leva, elige allí el lado de la copa: “interior” del cuerpo (parte superior de la base, cara inferior de la parte superior) o “exterior”; aplicarlo de nuevo cambia las fijaciones ya colocadas. Los soportes de estante siempre van bajo el estante.
- **El sistema de 32 mm** (activado por defecto): el espaciado entre puntos de fijación es múltiplo de 32 mm y los puntos están centrados en la unión, como necesitan los cabezales de taladrado. Desactívalo con “sistema de 32 mm” para el tipo de fijación elegido.
- **Orificios de reserva para soportes de estante:** un soporte de estante recibe 2 orificios debajo y 2 encima del estante, separados 32 mm, para que el estante se pueda mover. Ajusta el número en “Orificios de reserva” (se muestra cuando se elige un soporte de estante). Se omiten los orificios que saldrían del montante.
- **Modelos de herrajes** (.fr3d — cestas, bisagras, cerraduras, tomas de corriente): la paleta “Herrajes”, carpetas como en el disco. “Colocar” pone el modelo a la derecha de los módulos; luego muévelo en “Propiedades”. Sus orificios caen en los paneles que toca.
- Las bibliotecas de Baltlaminat y tus propios modelos son simplemente carpetas con archivos .fr3d. Añade carpetas con “+ Añadir carpeta…” en la paleta “Herrajes”; se recuerdan.

## Comprobaciones

“Herramientas → Análisis del modelo” (el icono de lupa) encuentra piezas que se intersecan, fijaciones fuera de los paneles, herrajes sin panel y piezas más grandes que la plancha. Haz clic en un problema para seleccionar sus piezas.

## Archivos de Bazis

- **Abrir .b3d** — el modelo se abre en solo lectura (piezas, despiece, exportación). Para cambiarlo, pulsa el icono de candado “Hacer editable”.
- **Exportar .b3d** — un modelo para Bazis-Mebelshchik.
- **Scripts de Bazis** (.js) — “Herramientas → Ejecutar un script de Bazis”. Funcionan los scripts que construyen y cambian el modelo; se muestran las ventanas de los scripts.

## Ediciones por un asistente de IA (MCP)

Mientras la ventana está abierta, un asistente de IA puede conectarse a ella (la herramienta `window_connect` del servidor MCP de CabinetCraft) y editar el proyecto en la pestaña activa: los cambios aparecen de inmediato, Ctrl+Z los deshace, “*” te recuerda que debes guardar. No hace falta guardar y volver a abrir el archivo. Funciona en Linux y macOS.

## Si algo no funciona

- El motivo de un error se muestra en rojo en la parte inferior de la ventana.
- El programa imprime cada acción en la terminal desde la que se inició (`[команда] …`, `[ошибка] …`) — estas líneas ayudan a encontrar el problema.
- Un icono atenuado significa que falta una condición: no hay material, no hay nada seleccionado, etc. Pasa el cursor sobre él — la sugerencia lo indicará.