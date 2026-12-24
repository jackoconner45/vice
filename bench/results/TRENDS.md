# Performance trends

Measurements are recorded with host CPU, kernel, compiler versions, inputs and
median runs. Compile speed, RC/lifecycle overhead, memory use, computational
throughput and large-map scaling are kept separate so a change in one does not
hide a regression in another.

| Checkpoint | Compile self check/build (ms) | Runtime wall ratios (list/string/tree/mut) | Peak RSS ratios (same) | Compute ratio | Large-map (2000) |
|---|---:|---|---|---:|---:|
| Baseline `82889fa` | 99.9 / 513.9 direct | 0.66x / 0.91x / 1.20x / 1.43x | 1.00x / 1.00x / 1.24x / 0.99x | not measured | not measured |
| Post-restructure `compiler/` + readable assembly | 119 / 769 gate medians | 0.67x / 0.91x / 1.21x / 1.42x | 1.00x / 1.00x / 1.24x / 0.99x | 4.05x | 0.96x |
| Accepted agent-ergonomics state `e806ae7` (2026-12-24) | 102 / 1597 gate medians | 0.39x / 0.39x / 0.62x / 0.32x | 0.76x / 0.84x / 1.00x / 0.97x | 1.11x | 0.08x |

Sources: [compiler baseline](COMPILER.md), [runtime gate](RESULTS.md),
[compute trend](COMPUTE.md) and [large-map scaling](SCALING.md). The
post-restructure compile medians include the budget script's shell timing
overhead and larger assembler input from readable runtime assembly. The final
row records the accepted state after parameter effects and `inout` result-shell
RC elision; the compute loop is now 1.11x C, and the earlier 4.05x entry is
preserved as history. Evaluated and removed optimizer experiments are recorded
in [optimizer experiment outcomes](../../docs/decisions/optimizer-experiments.md).

Update this table after intentional benchmark changes: run
`./dev bench compiler`, `./dev bench runtime --record`,
`python3 bench/compute.py --record` and `python3 bench/scale.py --record` on
the same quiet host, and record a new checkpoint row rather than overwriting
older rows.
