# Roadmap

Vice aims to make native programs easy for agents to write and check.
The design favors predictable syntax, structured feedback, automatic memory
management and fast compilation. Competitive performance across a broad range
of workloads remains a goal. The [runtime measurements](bench/results/RESULTS.md)
cover four allocation and collection workloads.

## Near-term priorities

These are proposed engineering priorities without release dates.

1. **Extend ownership verification.** Keep `VICE_VERIFY_IR=1` in the bootstrap
   gate and add cases whenever lowering introduces instructions or transfer
   rules, including branch joins, loops, repeated arguments, captures and early
   returns.
2. **Maintain compute throughput.** Constant-divisor strength reduction and
   scalar-loop coloring keep the pure arithmetic loop at 1.11x C paired CPU
   time with output parity and no compile-budget regression
   ([native decision](docs/decisions/native.md#stage0-baseline-update-for-constant-division-and-scalar-loop-coloring)).
   [COMPUTE.md](bench/results/COMPUTE.md) is recorded on a quiet host; keep the
   2.0x C ceiling as the regression gate and review the removed optimizer
   experiments in [optimizer outcomes](docs/decisions/optimizer-experiments.md).
3. **Expand generated and property testing.** Keep property seeds fixed, add
   ownership and multi-module generators, and minimize every failure into a
   permanent [regression fixture](tests/regression/).
4. **Review large compiler modules.** Keep `checker`, `parser`, `loader` and
   `lower` under review for independent responsibilities; extract a module
   when its interface and tests are clear, not for line counts. Revisit
   incremental compilation only when application compile budgets require it.
5. **Maintain performance trends.** Add new benchmark checkpoints to
   [TRENDS.md](bench/results/TRENDS.md) with host, toolchain, input and median
   details, and keep compile speed, RC overhead, memory use and throughput
   separate.
6. **Improve the agent authoring loop.** Assess the
   [agent ergonomics proposals](docs/language/agent-ergonomics.md) — truthful
   whole-project checking, machine-readable symbol queries and syntax that
   removes common agent errors — against the surface checklist and compile
   budget.

## Open decisions

- The frozen-stage0 compiler subset and stage1-only testing policy are
  [recorded in the self-hosting guide](docs/development/self-hosting.md#compiler-source-subset-and-stage1-only-features).
- Compatibility, deprecation and release rules are
  [accepted for v0.7](docs/decisions/compatibility.md).
- Scalable compilation, symbol/type queries, comprehensive checking and
  Vice-written tools are [evaluated and deferred](docs/decisions/tooling.md)
  until measured application compile budgets, editor/agent consumers or
  escaped dead-body errors justify them.
- How should modules, visibility, dependency versions and separate compilation
  scale to larger projects?
- How should Vice expose resources, concurrency and foreign code while
  preserving value semantics and predictable lifetime management?

## Deferred

Trait objects, associated types, const generics, specialization,
raw pointers, a C FFI, a registry, incremental compilation, an LSP and more
target platforms have no scheduled release. Alternative backends, tracing
collection and further reuse optimizations depend on measurements and the
[design decisions](docs/decisions/index.md). See the [changelog](CHANGELOG.md)
for shipped work.
