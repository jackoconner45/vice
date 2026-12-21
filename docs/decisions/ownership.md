# Value semantics and automatic ownership

**Accepted for v0.2–v0.3, refined in v0.6.** Copies and calls leave the
source value usable. Mutation changes only the receiving binding. Safe
values cannot form reference cycles. This permits automatic reference
counting (RC) without a cycle collector or user-facing lifetime rules.
The alternative of enforcing moves in the checker would expose ownership
costs in ordinary source code.

Share managed storage until a write needs a private copy. Unique receivers
can mutate in place. Shared writes can copy a whole collection, and
repeated structural comparisons can become quadratic. Preserve observable
value semantics even if storage changes.

## Ownership lowering

Use a typed control-flow graph with numbered slots. Assigning merge
results to slots avoids separate ownership rules for SSA phi nodes.
Last-use analysis follows the [Perceus approach](https://microsoft.com/en-us/research/wp-content/uploads/2020/11/perceus-tr-v4.pdf).
Explicit duplication and release let the backend consume concrete values
without reconstructing liveness. The original C object model was superseded
by the [native runtime](native.md). v0.6 reduced reference traffic through
borrowed builtin arguments, specialized helpers and pooled allocation.

**Development verification in stage1.** The original design ran a verifier
after ownership lowering to detect invalid uses, double releases and leaks.
Commit `5a1700b` removed the extra production pass to reduce compilation
work. Stage1 keeps the verifier behind `VICE_VERIFY_IR=1` for development
and CI; the [bootstrap gate](../../scripts/bootstrap_gate.sh) enables it
for the self-build, conformance and differential runs. Normal compilation
leaves it off, so [the pass](../architecture/compiler.md) must still balance
ownership on every path. Golden execution tests exercise individual paths
and do not prove this property by themselves. See the
[native ABI](../architecture/native-abi.md) for object layouts and transfer
rules.

## Revisit conditions

Reconsider verification if ownership regressions escape tests or new
instructions complicate transfer rules. Dropping a million-node list can
exhaust the stack. Evaluate [iterative cleanup](../../ROADMAP.md#near-term-priorities). Profile shared writes and comparisons before
changing representations. The [runtime thresholds](performance.md)
govern static reuse specialization and any reconsideration of tracing.
