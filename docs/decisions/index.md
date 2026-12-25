# Design decisions

These records preserve the reasoning behind the v0.2–v0.6 decisions
recorded on 2026-12-19 and updated for self-hosting on 2026-12-20.
See [compiler architecture](../architecture/compiler.md) for the current
implementation and the [roadmap](../../ROADMAP.md) for open work.

| Decision | Status |
| --- | --- |
| [Language growth and library boundaries](surface.md) | Accepted |
| [Value semantics and automatic ownership](ownership.md) | Accepted |
| [Reachable specialization](specialization.md) | Accepted |
| [Native output and bootstrap](native.md) | Accepted |
| [Stage0 baseline update for optimized codegen and runtime](native.md#stage0-baseline-update-for-optimized-codegen-and-runtime) | Accepted for v0.7 |
| Stage0 baseline update for execution and memory optimizations | Accepted for v0.7 ([native](native.md#stage0-baseline-update-for-execution-and-memory-optimizations)) |
| Stage0 baseline update for codegen and runtime cleanup | Accepted for v0.7 ([native](native.md#stage0-baseline-update-for-codegen-and-runtime-cleanup)) |
| [Stage0 baseline update for execution and memory optimization pass](native.md#stage0-baseline-update-for-execution-and-memory-optimization-pass) | Accepted for v0.7 |
| [Stage0 baseline update for scalar-struct escape analysis](native.md#stage0-baseline-update-for-scalar-struct-escape-analysis) | Accepted for v0.7 |
| Stage0 baseline update for iterative destruction | Accepted for v0.7 ([native](native.md#stage0-baseline-update-for-iterative-destruction)) |
| [Compile and runtime budgets](performance.md) | Accepted |
| Tree interpreter and proposed C99 output | Superseded by [direct native output](native.md) |
| Always running the ownership verifier | Superseded in stage1; available behind `VICE_VERIFY_IR=1` for development ([ownership](ownership.md)) |
| Compatibility, deprecation and releases | Accepted ([compatibility](compatibility.md)) |
| Scalable compilation and query tooling | Evaluated and deferred with revisit conditions ([tooling](tooling.md)) |

Keep significant decisions here. When replacing one, mark its status and
link to the new record so earlier constraints and tradeoffs remain visible.
