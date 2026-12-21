# Roadmap

Vice aims to make native programs easy for agents to write and check.
The design favors predictable syntax, structured feedback, automatic memory
management and fast compilation. Competitive performance across a broad range
of workloads remains a goal. The [runtime measurements](bench/results/RESULTS.md)
cover four allocation and collection workloads.

## Near-term priorities

These are proposed engineering priorities without release dates.

1. **Extend ownership verification.** The development verifier is restored
   behind `VICE_VERIFY_IR=1` and exercised by the bootstrap gate. Add cases
   whenever lowering introduces instructions or transfer rules, including
   branch joins, loops, repeated arguments, captures and early returns.
2. **Make deep destruction reliable.** Discard a million-node list without
   traversing it first. Require success on a normal Linux stack. The current
   [list benchmark](bench/list_sum.vc) consumes nodes as it walks.
3. **Strengthen correctness tests.** Cover combinations of enum payloads in
   exhaustiveness checks, UTF-8 search and numerical extremes. Add generated
   programs, independent expected results and minimized regressions.
4. **Separate compiler phases.** Measure module-loading overhead first.
   Extract one component at a time, checking bootstrap parity and compile
   budgets after each change. Keep the frozen Rust tree in place.
5. **Broaden benchmarks.** Measure large maps, numeric loops and multi-module
   applications. Use profiles to guide changes to representations and code
   generation. Compare independent builds as well as successive bootstraps.

## Open decisions

- The frozen-stage0 compiler subset and stage1-only testing policy are
  [recorded in the self-hosting guide](docs/development/self-hosting.md#compiler-source-subset-and-stage1-only-features).
- How should modules, visibility, dependency versions and separate compilation
  scale to larger projects?
- How should Vice expose resources, concurrency and foreign code while
  preserving value semantics and predictable lifetime management?
- Which editor and agent tools need whole-project diagnostics, including
  checks of unreachable function bodies?

## Deferred

Trait objects, associated types, const generics, specialization,
raw pointers, a C FFI, a registry, incremental compilation, an LSP and more
target platforms have no scheduled release. Alternative backends, tracing
collection and further reuse optimizations depend on measurements and the
[design decisions](docs/decisions/index.md). See the [changelog](CHANGELOG.md)
for shipped work.
