# Tooling and scalability evaluation

**Evaluated for v0.7; deferred until a concrete need appears.** The active
compiler is self-hosted, uses flat sibling modules under `compiler/src/` and
keeps a single-invocation, offline-friendly pipeline. These choices keep the
bootstrap and diagnostic paths simple.

## Scalable compilation

The module loader parses the entry graph per invocation and qualifies names
with `$`. Self-check and self-build stay inside the compile budget with 25
modules, and the multi-module example and compiler self-build exercise
multi-file applications. Reproducible builds intentionally do not use a
sibling `.vobj` cache; stale caches are verified not to affect output.

Revisit for incremental or parallel compilation only when a real multi-module
application approaches the compile budget or a measured edit-build latency
target. Acceptance: a design note with measured baseline, deterministic
output and bootstrap fixpoint preserved, and no stale sidecar behavior.

## Machine-readable symbol and type queries

JSON diagnostics are the stable editor/agent interface today. A symbol/type
query interface would need a versioned schema, deterministic ordering and
tests against the typed IR/checker data. Defer until an editor or agent tool
needs whole-project symbols or types beyond diagnostics; add the schema and
query tests together with the consumer.

## Comprehensive checking

Checking follows reachability from `main` or `test_*` roots and deliberately
skips unused function bodies for compile speed. Declaration, parse, import
and trait-signature errors still fail. Revisit when a dead-body error escapes
the regression suite or an editor/agent workflow needs whole-project
checking. Acceptance: checking every loaded body stays within the compile
budget and updates the dead-function/reachability fixtures and reference
documentation together.

## Vice-written development tools

Development tools should use the bundled libraries and self-hosted compiler
rather than introducing a separate runtime or large dependency. Evaluate
specific tools as maintenance needs arise, with tests and documentation next
to the existing scripts/tools layout.
