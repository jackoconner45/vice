# Compile and runtime budgets

## Compilation

**Accepted from v0.3, retargeted to stage1 after self-hosting.** Gate
feedback latency in CI to catch regressions in both small programs and
compiler-sized inputs. [The budget script](../../scripts/compile_budget.sh)
owns the median ceilings for checking, building and testing. Build times
include assembly and linking. Rust bootstrap time and the reported hello
run time have no ceilings.

Investigate runner noise and host tool changes when results shift. Fix
regressions in the same change or obtain owner approval for a measured
revision. Revisit workloads if they cease to represent actual projects.

## Automatic memory management

**Accepted for v0.6.** Compare against equivalent, explicitly freed C
implementations on the same host to bound the cost of automatic management.
The [reviewed results](../../bench/results/RESULTS.md) cover four workload
shapes and one environment; [TRENDS.md](../../bench/results/TRENDS.md),
[COMPUTE.md](../../bench/results/COMPUTE.md) and
[SCALING.md](../../bench/results/SCALING.md) record separate compile, compute
and large-map trends. These ratios measure whole programs, including
allocation and code generation. They cannot isolate RC overhead.

Use checksum-validated runs on a quiet machine. For a gate decision repeat
on a second day and use the worse median. This is a review policy separate
from the CI compile budget. Other languages and arena baselines are
informational. Change thresholds only with evidence and owner approval.

- Pass when **each workload** stays at or below **2× C** for both median
  wall time and median peak resident memory. Continue with the current
  [ownership model](ownership.md).
- Above 2× memory, first investigate retention, last-use placement and
  avoidable copy-on-write clones.
- Above 2× on either metric, review borrow inference and ownership
  elision, evaluate static Perceus reuse analysis and specialization,
  then verify unique mutation in `mut_loop`. Remeasure. Also revisit
  static reuse if RC operations exceed 25% of profile samples.
- If any ratio remains above **3×** after optimization, or allocation-heavy
  workloads remain above **2×** with duplication, dropping and freeing
  above **25%** of samples, prepare an owner-reviewed comparison of further
  ownership analysis and tracing GC, including native stack maps.
  Implementing a collector requires separate explicit approval.
