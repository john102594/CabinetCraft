# guillotine

Puerto a Rust del módulo `rectangleguillotine` de
[PackingSolver](https://github.com/fontanf/packingsolver) para optimización de
corte 2D por guillotina: instancia, CSV/JSON, solución y certificado,
reducción, maximal-spaces, DP de copias ilimitadas, SVC, sequential
feasibility y LP/MILP opcional con HiGHS.

Documentación completa, estado de paridad y limitaciones:
[`../README.md`](../README.md).

```bash
cargo run --release --bin guillotine -- --help
cargo test                      # núcleo, Rust puro
cargo test --features lp        # incluye HiGHS (CMake + C++)
```

Licencia MIT; el código portado deriva de PackingSolver (MIT, (c) 2020
Florian Fontan). Texto completo en [`LICENSE`](LICENSE).
