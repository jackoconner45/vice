# Optimizer experiment outcomes

**Evaluated 2026-12-24 and completed 2026-12-25 for the agent-ergonomics
§4.2 optimizer list.** The ordered work was to implement the remaining
optimizer passes while preserving deterministic output, the bootstrap fixpoint
and the compile budget, and to remove any change that harmed performance
instead of tuning around it.

## Accepted

Reference-count elision for `own` and `inout` transfers (§4.2 #6) landed in
`16c7a25`: general `inout` result shells are unpacked with `unpack_struct`,
moving owned fields out without reference-count increments and freeing the
bare shell directly. A 300,000-iteration owned-`Vec` `inout` microbenchmark
moved from 0.006552s to 0.006179s median (~5.7% faster) with output parity and
no compile-budget regression. Native coverage is in
[tests/regression/inout_rc_elision.vc](../../tests/regression/inout_rc_elision.vc)
and [tests/regression/param_effects.vc](../../tests/regression/param_effects.vc).

Scalar replacement for non-escaping scalar-only aggregates (§4.2 #5) landed
after the approved stage0 refresh. Lowering replaces local allocations whose
fields are all `i64`, `f64` or `bool` and whose uses are limited to field
reads, field writes, drops and value copies. A 2,000,000-iteration
struct-read microbenchmark moved from 0.009778s to 0.002617s median (~73%
faster; 30 interleaved runs) with output parity. A paired compiler self-build
measurement was 2,141.6 ms versus 2,118.3 ms for the preceding compiler
(~1.1% slower) and all compile budgets pass. Native coverage is in
[tests/regression/scalar_replacement.vc](../../tests/regression/scalar_replacement.vc).
The frozen stage0 Rust lowering mirrors the pass so `stage1 == stage2 == stage3`.

## Removed after measurement

### Loop-invariant hoisting and rematerialized constants (§4.2 #2)

The backend experiment removed dead constant-divisor materialization, used an
immediate remainder divisor, and hoisted the magic multiplier into a
callee-saved register. Three binaries were timed on the same host in 30
alternating runs of `compute_loop`:

| Build | Median | Minimum |
|---|---:|---:|
| Original | 0.030419s | 0.029254s |
| Dead-constant removal + immediate divisor | 0.030956s | 0.029692s |
| Plus magic multiplier hoist | 0.030971s | 0.029996s |

Both variants were consistently slower (~1.7–1.8%). The worktree was reverted
without alignment or padding tuning. Accepted automatic codegen changes also
affect compiler self-build output and require the
[stage0 baseline refresh](../development/self-hosting.md#changing-the-baseline)
when they change compiler-source codegen.

### Bounds-check elimination (§4.2 #4)

A lowering analysis marked `LoadIndex` unchecked for canonical
`while (i < len(v)) { ... v[i] ... i = i + 1; }` loops with a zero initial
value, unmodified target and reads before the increment. Conformance (148
checks), IR verification and non-canonical bounds checks passed. A tight
20 x 200,000 indexed-read microbenchmark was slower:

| Build | Median | Minimum |
|---|---:|---:|
| Original | 0.009817s | 0.009524s |
| Bounds-check eliminated | 0.012709s | 0.012568s |

The shorter loop body placed the back edge across a cache-line boundary and
regressed by about 30%. The change was reverted rather than adding alignment
workarounds. Canonical loops also occur in compiler source, so any accepted
version would need the approved stage0 baseline refresh for the fixpoint.

### Small-function inlining and `#[inline]` hint (§4.2 #5)

A pure scalar-function inliner with default and `#[inline]` thresholds passed
verification and conformance; a 2,000,000-iteration helper-loop benchmark
moved from 0.006400s to 0.004039s median (~37% faster). Compiler self-build
regressed from 1589/1616/1601 ms on same-day `main` to
1627/1650/1620/1649 ms on the branch (~2%), and the compiler binary grew from
2,339,184 to 2,368,080 bytes (+1.2%). Because the regression is relative to
the current accepted state rather than the original 1655 ms baseline, the
change was reverted. Automatic inlining of compiler-source helpers would also
alter compiler self-build codegen and require a stage0 baseline refresh.

## Revisit conditions

Revisit an individual experiment only with a quiet-host paired measurement, an
explicit owner-approved stage0 baseline refresh where compiler-source codegen
changes, and a design that avoids the measured regression or code-layout
sensitivity.
