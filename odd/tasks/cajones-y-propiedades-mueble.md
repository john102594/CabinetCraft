# Cajones por espacio, reajuste al cambiar uno y propiedades del mueble desde el árbol

## Specs

**S1 — Número X de cajones con escala automática.**
En la herramienta «Cajones en un hueco» el campo **Cajones** (1…20) reemplaza las alturas manuales; los frentes se crean con altura automática (0) y se reparten el hueco por igual. En Propiedades → Mueble, la sección «Cajones por espacio» muestra un campo **Cajones** por espacio: cambiar la cantidad reinicia la pila a alturas automáticas iguales (sin puertas); con puertas reparte por igual el alto total actual (o 300 mm en una pila nueva). Un botón **Alturas automáticas** restablece una pila con alturas individuales. `+ Cajones en un espacio` crea un espacio nuevo con un cajón automático.

**S2 — Cambiar el tamaño de un cajón reajusta los demás.**
En Propiedades → Frentes, el alto de un frente de cajón se edita directamente: el comando `front.resize {cabinet, front, height}` fija ese frente y reescala proporcionalmente los demás frentes de su espacio para conservar el alto de la pila y las separaciones; los cajones (cajas) siguen al frente. `front.resize` rechaza puertas y alturas inválidas; los `FrontOverride.height` de la pila se limpian para que no peleen con el reajuste. La pila pasa de `drawers` heredado a `drawer_spaces` con alturas explícitas.

**S3 — Propiedades del mueble desde el árbol.**
Al hacer clic en la fila del mueble (o esquinero/encimera) en «Estructura del modelo», el panel Propiedades muestra directamente el editor del objeto (medidas, método, estantes, cajones, frentes, eliminar/explosionar) en vez de una pieza suelta; las piezas siguen seleccionándose individualmente al hacer clic en ellas. La selección de objeto se limpia al seleccionar una pieza, en 3D, al abrir o cambiar de documento.

## Log

L1 (2026-12-27): «Quiero poder agregar un numero x de cajones no siempre deben ser 3 en un espacio y los cajones se deben escalar automáticamente no debo meter las medidas yo manualmente, en las propiedades del cajón debo poder cambiar el tamaño de uno y eso debe rescatar los otros».
L2 (2026-12-27): «Tambien que al elegir el mueble en el tree me permita modificar sus propiedades medidas método y demas ahora no deja modifcarlo».
