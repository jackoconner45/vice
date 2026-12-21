# Language growth and library boundaries

**Accepted.** Predictable syntax, deterministic behavior and short feedback
loops matter for machine authors. Every addition also has to work in a
self-hosted compiler. Prefer a library to syntax, an existing primitive to
a new type and lowering to a new special case in the checker.

## Proposal checklist

1. Name the milestone and concrete blocker, including the affected file
   or feature. Convenience alone does not establish a bootstrap need.
2. Explain the effect on explicit control flow, fixed evaluation order,
   deterministic output, grammar size, the single toolchain binary and
   ease of implementation in stage1. Disclose every conflict for owner review.
3. Estimate parsing, checking, lowering and specialization costs against
   the [compile budget](performance.md). Include measurements where available.
   A convenience feature requiring whole-program analysis fails unless
   it blocks bootstrap.
4. Classify new values as scalar or owned. Account for duplication,
   release, copy-on-write, uniqueness, aliases, cycles and any new IR or
   runtime operations. Reject requirements for mutable references, hidden
   shared mutation or a cycle collector.
5. Identify alternatives and an exit plan. State when a stopgap will be
   removed or replaced, or which evidence would reopen a deferral.
6. Update the [language reference](../language/reference.md), grammar,
   stable diagnostic codes and golden tests. Check formatting idempotence,
   determinism, bootstrap and parity. Ship accepted features fully supported
   without user-facing feature flags.

## Verdicts

Record a dated decision here with the rationale. **Accept** only with owner
approval, a named milestone and the checklist complete. **Defer** by default
outside bootstrap needs and record a concrete trigger. Re-audit stopgaps
at each milestone and document any cancelled exit.

**Reject** unneeded syntactic sugar, operator overloading, user macros or
procedural code generation, implicit conversions or globals, exceptions,
null, build scripts or plugins, default borrow checking or tracing garbage
collection, and nondeterministic iteration or diagnostics. Record why a
proposal failed to avoid reopening it without new evidence.

Changes to grammar or semantics require explicit approval and the
[self-hosting baseline procedure](../development/self-hosting.md).
Compiler source must remain buildable by frozen stage0.

## Library scope

Through v0.5 the compiler's own needs set the builtin scope, from value
containers and byte-oriented text through host processes and testing.
This kept bootstrap small at the cost of limited text support and map key
types. Starting with v0.6, [bundled Vice libraries](../stdlib/index.md) have
expanded that scope. Manifest dependencies name bundled libraries.

Revisit builtins when a concrete use cannot be served by Vice source.
Registry, versioning, lockfiles and vendoring remain owner decisions.
Package proposals must pass the same checklist and preserve the single
toolchain without requiring incremental compilation or package-specific
code generation.
