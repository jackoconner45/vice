# Compiler and bootstrap baseline

Measured on 2026-12-21 in a clean worktree at `main` commit `82889fa`.

Environment matches the runtime gate: Intel Core i5-6500T at 2.50 GHz,
4 cores, Linux 7.0.0-44-generic, `cc` (Ubuntu 15.2.0-16ubuntu1) 15.2.0,
`rustc` 1.98.1. Stage1 was bootstrapped offline by frozen stage0. Jobs ran
one at a time. Wall times are medians unless noted.

## Compile baseline

Direct medians of 7 runs after one warmup, using `build/vice` built by
`./dev build`:

| Workload | Command | Median | Range |
|---|---|---:|---:|
| Self check | `vice check compiler/src/main.vc` | 99.9 ms | 98.8-100.4 ms |
| Self build | `vice build compiler/src/main.vc -o OUT` | 513.9 ms | 510.8-527.8 ms |
| Corpus check | `vice check bench/corpus/main.vc` | 19.0 ms | 18.5-19.6 ms |
| Corpus build | `vice build bench/corpus/main.vc -o OUT` | 57.4 ms | 56.5-58.6 ms |
| Hello check | `vice check hello.vc` | 1.00 ms | 0.96-1.15 ms |
| Hello build | `vice build hello.vc -o OUT` | 35.9 ms | 35.6-36.3 ms |
| Golden tests | `vice test tests/compiler/test_suite.vc` | 39.0 ms | 37.7-39.3 ms |

The 5-run budget gate passes (`./dev bench compiler`): self check 106 ms
(ceiling 500), self build 523 ms (5000), hello check 7 ms (25), hello build
43 ms (150), corpus check 26 ms (250), corpus build 65 ms (1000), golden test
46 ms (2000), run hello 44 ms (informational). The gate invokes `date`
through the shell around each command, adding roughly 5-7 ms to each sample,
so the direct table above is the baseline for small commands.

## Bootstrap baseline

Medians of 5 runs bootstrapping from the frozen stage0 binary. Every run
checked that stage1, stage2 and stage3 were byte-identical:

| Step | Median | Range |
|---|---:|---:|
| stage0 builds stage1 | 915.6 ms | 906.0-960.4 ms |
| stage1 builds stage2 | 514.9 ms | 510.1-521.2 ms |
| stage2 builds stage3 | 510.8 ms | 510.1-529.3 ms |
| Full chain | 1944.0 ms | 1929.4-2010.9 ms |

`scripts/bootstrap_gate.sh --skip-conformance` took 2.11 s. The full
`scripts/bootstrap_gate.sh` took 11.67 s, including formatting, temporary
isolation, 101 conformance checks and 227 differential checks.

## Runtime baseline

The reviewed runtime baseline remains [RESULTS.md](RESULTS.md) on the same
host and toolchain. Re-running `./dev bench runtime` without `--record`
confirmed its environment and passed all four workloads: `list_sum` 0.043 s
(0.69x C) and 1.00x RSS, `string_build` 0.026 s (0.91x) and 1.00x RSS,
`tree_fold` 0.086 s (1.21x) and 1.24x RSS, `mut_loop` 0.104 s (1.44x) and
0.99x RSS. Wall medians differ by at most 0.002 s and RSS medians by at
most 4 KB from the tracked results; no tracked update was needed.

## Single-file versus equivalent multi-file compiler

An equivalent 13-module source was generated mechanically in an ignored
`build/experiments` directory: the current 405 functions and 173 type
declarations were assigned to the pre-flatten layout (`ast`, `backend`,
`checker`, `diag`, `format`, `ir`, `lexer`, `loader`, `main`, `manifest`,
`parser`, `tyutil`, `util`) and reference imports were added. Both source
forms were built by frozen stage0. The multi-file compiler passed 101/101
conformance checks and 227/227 differential checks against stage0.

Alternating runs used the same single-file compiler binary on the equivalent
single-file and multi-file source:

| Workload | Single-file source | Multi-file source | Delta | Ratio |
|---|---:|---:|---:|---:|
| Self check | 99.21 ms | 108.92 ms | +9.71 ms | 1.098x |
| Self build | 510.17 ms | 525.50 ms | +15.33 ms | 1.030x |

Eleven alternating pairs were used for the single-file binary; seven pairs
for the multi-file binary. The multi-file binary showed the same direction
and size of difference: self check 94.91 to 106.68 ms (+11.77 ms), self build
509.17 to 525.53 ms (+16.36 ms). Its absolute self-check time differs from the
single-file binary by about 4 ms, consistent with changed code layout and
module-qualified names, while the single-file to multi-file delta stays
comparable.

The overhead is module loading and AST rewriting, not code generation.
Phase timings below show about 13 ms on check and 15 ms on build: binding
tables take about 1 ms and the AST rewrite copy about 15 ms, while parsing
the same declarations across 13 files takes about the same time as parsing
the single file. Checking, lowering and native emission stay within 1-3 ms.

## Load, name-resolution and copy profile

Method: phase timestamps using `time_now_ms()` in an experimental copy of
the stage1 source (7-run medians), plus `gprof` sampling (10 ms interval) on
a stage1 binary linked with `cc -pg` over 50 self-check and 10 self-build
runs per source. Linux `perf` was unavailable (`kernel.perf_event_paranoid=4`).
Stage1 emits hand-written assembly, so `gprof` has self-time samples but no
call counts; percentages are approximate. All experimental sources and raw
outputs stayed under ignored `build/`.

| Phase (ms) | Check single | Check multi | Build single | Build multi |
|---|---:|---:|---:|---:|
| `load_entry` total | 53 | 66 | 53 | 66 |
| - entry parse | 53 | 2 | 53 | 2 |
| - module parse/scan | - | 48 | - | 48 |
| - binding tables | - | 1 | - | 1 |
| - AST rewrite copy | - | 15 | - | 15 |
| `check_full` total | 42 | 39 | 41 | 40 |
| - declaration collection | 3 | 2 | 2 | 2 |
| - concrete data/traits/impls | 1 | 1 | 1 | 1 |
| - concrete reachability | 0 | 0 | 0 | 0 |
| - function body checking | 38 | 36 | 37 | 37 |
| Lowering | - | - | 96 | 101 |
| `source_combined` / line index | - | - | 0 / 0 | 1 / 0 |
| Native backend (emit + `as` + `cc`) | - | - | 308 | 303 |

Standalone medians for these runs were 99.2/108.9 ms for check and
510.2/525.5 ms for build; phase rows can sum a few milliseconds short
because of 1 ms timer rounding.

Sampled self time (`gprof`):

- **Check (single):** runtime allocation/RC/maps/strings about 46%, parser
  and lexer about 35%, checker about 15%. Top entries: `vfn_lex` 16%,
  `vice_obj_new` 13%, `vice_dup` 9%, `vfn_expr` 6%, `vice_str_eq` 5%,
  `vice_drop` 4%, `vice_map_get` 3%, `vfn_ck_lookup` 1.6%.
- **Check (multi):** runtime about 50%, parser and lexer about 25%, checker
  about 13%, loader about 8% (`rewrite_expr` 4.3%, `rewrite_stmt` 1.6%,
  `bind_find` 0.8%). Top entries: `vice_obj_new` 12%, `vice_dup` 12%,
  `vice_drop` 8%, `vfn_rewrite_expr` 4.3%.
- **Build (both):** runtime about 54%; lowering/ownership IR about 18%,
  backend emission about 7%, checker 4-6%, parser and lexer 9-11%. `vice_dup`
  is the largest single entry at 15-20% of sampled self time.

Loading is dominated by lexing/parsing. Name declaration collection is only
2-3 ms; body checking and map/string lookups dominate correctness work.
Copying shows up in two places: the multi-file AST rewrite (15 ms, repeated
value copies in `rewrite_*`) and the runtime ownership layer (`vice_obj_new`,
`vice_dup`, `vice_drop`, map/string operations), which accounts for roughly
half of sampled self time. `source_combined` and line indexing are negligible
for 13 files (about 1 ms). Module extraction should therefore avoid adding
AST rewriting passes or extra binding-table rebuilds.

## Post-restructure verification

Measured after the compiler extraction and readable-assembly change on the
same host and toolchain. `./dev bench compiler` medians (5 runs, including
shell timing overhead): self check 119 ms (ceiling 500), self build 769 ms
(ceiling 5000), hello check 7 ms (25), hello build 43 ms (150), corpus check
25 ms (250), corpus build 66 ms (1000), golden test 47 ms (2000), run hello
44 ms informational. The extra self-check time is module loading, and the
extra self-build time is larger assembler input from readable runtime
strings; both remain well inside the agreed ceilings. `./dev bench runtime`
passed all four workloads: `list_sum` 0.040 s (0.67x C, 1.00x RSS),
`string_build` 0.026 s (0.91x, 1.00x), `tree_fold` 0.084 s (1.21x, 1.24x),
`mut_loop` 0.104 s (1.42x, 0.99x). The bootstrap gate passed the
stage1 == stage2 == stage3 fixpoint, 102 conformance checks and 227
differential checks with the IR verifier enabled. The refactored compiler
also passed the 227-case differential suite against the saved pre-refactor
stage1 binary (`build/reference/vice-original`).
