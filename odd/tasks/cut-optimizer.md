# Optimizador de corte: motor guillotine de CutOptimazing integrado en CabinetCraft

Objetivo: el motor Rust de optimización de corte (`guillotine`, port de `packingsolver`) pasa a ser el motor de corte de CabinetCraft dentro de la misma app: el código vive en este repo, compila con el workspace y alimenta la misma cadena que hoy usa el nesting voraz (GUI, CLI, MCP, documento PDF y presupuesto).
Rama: `feat/cut-optimizer`. Entrega: commits por unidad de trabajo; push y PR los decide el usuario. Runner: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all`.

## Specs

**S1 — El motor de CutOptimazing es el optimizador de corte de CabinetCraft, en la misma app.**
Cita del usuario: «quiero implementar el optimizador de corte en la app que tengo en la carpeta CutOptimazing en este mismo pc es un fork de app que tenia en cpp y migre a rust ya esta lista entonces quiero que sea el motor de optimizacion de corte de cabinetcraft pero que quede integrado en la misma app no que sea una app aparte».
Aceptación: una corrida de corte del proyecto usa el motor `guillotine` y su resultado llega a la GUI, al CLI, al MCP, al documento PDF y al presupuesto, sin una app ni un binario aparte.

**S2 — Todo el código del motor vive en este repo y compila con CabinetCraft.**
Cita del usuario: «En resumen si quiero que todo el código esté en este reporte ese código es mio asi que la idea es integrarlo acá como un modulo puede ser pero que quede todo al buildear cabinet».
Aceptación: `cargo build --workspace`, `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` pasan con el crate del motor dentro del workspace; el crate conserva su `LICENSE` MIT y `NOTICE.md` lo atribuye.

**S3 — Supuesto: reproducibilidad.**
`docs/ARCHITECTURE.md:9` exige que el nesting sea reproducible. El motor corre en modo determinista y cada corrida guarda motor y parámetros.
Aceptación: dos corridas con los mismos grupos y parámetros dan el mismo layout.

**S4 — Supuesto: ninguna pieza se pierde.**
Una pieza que no entra en la placa útil sigue apareciendo en `Layout::too_big`; si el motor falla o deja piezas sin colocar, la corrida cae al motor voraz actual y lo informa.
Aceptación: los tests de `nest.rs` que hoy verifican `too_big`, veta y kerf siguen pasando con el motor nuevo.

**S5 — Supuesto: el motor voraz actual queda disponible.**
`nest::nest` sigue existiendo como motor «rápido» seleccionable; no se borra.
Aceptación: `cut.run` acepta el motor como parámetro y la corrida lo recuerda.

## Tasks

| ID | Spec | Qué | Ruta | Estado | Evidencia |
|---|---|---|---|---|---|
| T1 | S2 | Vendorizar `guillotine` en `vendor/cutopt/guillotine` con sus fixtures y corpora, atribución en NOTICE.md, workspace verde | inline | hecho | 734ffaf — 407 tests verdes, clippy y fmt limpios |
| T2 | S1,S3,S4 | Adaptador en el core: `nest::Item`/`Params` → `InstanceBuilder` → `optimize` → `nest::Layout`, con tests | inline | hecho | 5ee9e24 — 7 tests; 94 piezas: 9 placas contra 10 del voraz en 0,6 s |
| T3 | S1,S5 | Selección de motor y persistencia en `cut::Run`/`BoardRun` y `job::cut`; `cut.run` con `engine` | inline | hecho | 8e6c30a — `cut.run` con `engine`, `Run`/`BoardRun` lo guardan, `refresh` lo conserva |
| T4 | S1 | Exponer el motor en GUI, CLI y MCP | inline | hecho | 889ce58 — selector en las dos ventanas, `--engine` en la CLI, `engine` en `cut`/`cut_run`/`export`; CLI probada con `cocina-1910` y una copia de `cocina-john` |
| T5 | S1-S5 | Docs (ARCHITECTURE, MCP, DOCUMENTS, BACKLOG, ROADMAP) y cierre | inline | hecho | fmt y clippy limpios, 68 binarios de test del workspace en verde |

## Log

L1 (2026-12-12): «Quiero que me ayudes con una feature quiro implementar el optimizador de corte en la app que tengo en la carpeta CutOptimazing en este mismo pc es un fork de app que tenia en cpp y migre a rust ya esta lista entonces quiero que sea el motor de optimizacion de corte de cabinetcraft pero que quede integrado en la misma app no que sea una app aparte»
L2 (2026-12-12): «En resumen si quiero que todo el código esté en este reporte ese código es mio asi que la idea es integrarlo acá como un modulo puede ser pero que quede todo al buildear cabinet» — el motor se vendoriza dentro del repo, no como dependencia externa.
L3 (2026-12-12): mapas de `CutOptimazing/rust/guillotine` y del pipeline de corte de CabinetCraft. El motor es lib+bin, MIT, 0 `unsafe`, sin FFI salvo el feature opcional `lp` (HiGHS). `nest::nest` se llama solo en `cut.rs:219` y `job.rs:254`: el resto de la app cuelga de ahí.
L4 (2026-12-12): medido en el repo del motor con la toolchain local (cargo 1.99.0): `cargo clippy --workspace --all-targets` con 0 warnings, `cargo fmt --all --check` limpio y `cargo test --workspace` verde en 162 s. Los tres `search.json_guide_*.json` (141M/220M/249M) están en `.gitignore` y no se copian.
L6 (2026-12-12): T2 hecho. `nest_opt::optimize` convierte `nest::Item`/`Params` a `InstanceBuilder` y vuelve a `nest::Layout`. El motor no chequea ajuste contra el área útil, así que `too_big` se calcula antes de construir la instancia. Modo `NotAnytimeDeterministic` con `time_limit = INFINITY` y cola de tree search de 256: con 2048 (default del motor) tardaba 5 s y con 256 tarda 0,6 s para 94 piezas, con las mismas 9 placas. El perfil de dev compila el motor con `opt-level = 2`, como el core: sin eso eran 36 s.
L7 (2026-12-12): T3 hecho. `nest::Engine` (`Optimizer` por defecto, `Greedy` seleccionable), `nest_opt::nest_with` cae al voraz si el optimizador no puede colocar todo, `Run` guarda el motor pedido y cada `BoardRun` el que produjo el layout. `cut.run` acepta `engine`; `cut.refresh` re-anida cada corrida con su propio motor.
L8 (2026-12-12): T4 hecho. Selector de motor en la vista de corte de la ventana de piezas y en la pestaña Cut del proyecto (la lista de corridas muestra el motor de cada una); `cabinetcraft cut --engine`; `engine` en los tools MCP `cut`, `cut_run` y `export`; etiquetas nuevas en es.tsv y ru.tsv. Probado de punta a punta: `cut` sobre `out/cocina-1910.cabprt` con ambos motores y con un motor inválido (rechazado), y `cut.run`/`cut.history` sobre una copia de `out/cocina-john.cabprj`.
L9 (2026-12-12): T5 hecho. Docs: sección «Cutting engine» y árbol del workspace en ARCHITECTURE.md, `engine` en MCP.md, CUT-002 en BACKLOG.md, ROADMAP.md y DOCUMENTS.md. Verificación final: `cargo fmt --all --check` limpio, `cargo clippy --workspace --all-targets -- -D warnings` limpio, `cargo test --workspace` con 68 binarios en verde. Review nativo apagado (`gentle-ai review mode status`: off, decidido por global), así que no se inició ninguno.
L10 (2026-12-12): verificación independiente de solo lectura sobre el adaptador (T2–T4). Veredicto: S1–S5 cumplidos, con un blocker y nueve follow-ups. Blocker: un `kerf` o `trim` negativo llegaba a los motores — panic en debug, piezas solapadas en release, y con `trim` negativo el fallback voraz dejaba piezas fuera de la placa. Corregido: `Params::is_valid`, `optimize` rechaza y `nest_with` recorta, `cut_params`/`params_arg`/MCP `params`/CLI rechazan con mensaje y la ventana de proyecto acota sus campos. Follow-ups corregidos: las corridas guardadas antes del optimizador cargan como `greedy` (F1), el schema MCP de `export` declara `engine` (F2), la ventana muestra el motor de cada placa (F3), cada pieza debe colocarse exactamente una vez y no solo contarse (F4), una pieza sin tamaño va a `too_big` en vez de degradar la placa (F5) y el test de veta ahora prueba algo (F6). Quedan dos follow-ups documentados: el PDF re-anida con el motor por defecto en vez de usar la corrida seleccionada (F8) y el área útil fraccionaria se redondea a la baja (F7).
L11 (2026-12-12): recheck del blocker en las rutas reales: CLI `--kerf -5`, `--trim -5`, `--sheet 0x1000`, `project cut.run {"kerf":-5}` y `{"trim":-5}` y el tool MCP `cut` con `kerf: -5` devuelven error; el caso válido sigue funcionando. `cargo fmt --all --check` limpio, `cargo clippy --workspace --all-targets -- -D warnings` limpio y `cargo test --workspace` con 68 binarios en verde. Riesgo del cambio: ítem 5 (superficie de dependencias y CI: nuevo miembro del workspace y unos 150 s más de tests).
L12 (2026-12-12): pedido posterior del usuario: kerf de 5 mm y que el nesting use las dimensiones de los materiales de la biblioteca. Implementado: `cut::library_sheets` + `cut::params_for`, usados por `cut::sheet_map` y `job::params`, así que la biblioteca gana sobre la copia del documento y queda por debajo de un pedido explícito (`--sheet`, `--kerf`, `--trim`); todos los defaults de kerf pasaron de 4 a 5 y la CLI resuelve los flags como opcionales para no pisar la biblioteca. Biblioteca de esta máquina (`~/.config/cabinetcraft/materials.json`, con backup): todos los materiales con kerf 5 y agregado `Negro grafito 15 mm` (2440×2150, trim 10) para que el mueble de baño use la biblioteca. Ejemplo entregado: `out/mueble-bano-1200-optimizador.pdf`, 9 páginas A4 (vistas, frente acotado, detalle de gola, despiece, lista de cortes y los dos mapas de corte), generado con `out/plantillas/mueble-bano-1200.cabprt`. En este mueble el optimizador y el voraz dan las mismas 2 planchas (una por material, 22 y 16 piezas) porque el mueble entra holgado; la mejora del optimizador se ve en trabajos grandes (cocina de 94 piezas: 9 contra 10 planchas).
L5 (2026-12-12): T1 hecho. El crate quedó en `vendor/cutopt/guillotine` y no en `crates/` porque su suite lee `../tests/fixtures` y `../../packingsolver/data/...`: con esa ruta los corpora del C++ caen bajo `vendor/packingsolver` y todo lo sincronizado de CutOptimazing vive bajo `vendor/`. Copiados `rectangleguillotine/tests` (3,0 M), `rectangle/tests` (3,1 M), `rectangle/roadef2018` (820 K), `rectangle_solutions/roadef2018` (1,2 M) y `tests/fixtures` (72 K): 11 MB en total. Un test de la CLI del motor vuelca `search.json_guide_*.json` (141–249 MB) dentro del crate al correr la suite; quedan ignorados en `.gitignore` y se borran.
