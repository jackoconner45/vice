# Reachable specialization

**Accepted in v0.4.** Whole-project compilation makes it possible to
specialize from the selected entry points. Checking every potential
instance would waste compilation time. Runtime dictionaries would add
erased values and complicate native layouts and ownership.

Use local inference and static trait dispatch. Keep types as recursive
values and declarations keyed by qualified names. Cache a concrete
specialization once per compilation, including recursive references to
the same arguments. This gives ownership lowering concrete layouts and
avoids rebuilding repeated instances. Unreached bodies
can hide errors until called. See [checking and specialization](../architecture/compiler.md)
for how roots and declaration checks differ.

Specialization can multiply code size. Recursion that keeps changing
type arguments can grow without bound. Stop with `E0801` on exceeding
4,096 total instantiations or `E0802` on exceeding 256 for one definition.
There is no silent fallback to dynamic dispatch.

**Revisit** if a real program hits a cap or specialization dominates
[compile time](performance.md). Measure instance counts, output size and
assembly and link time before raising limits or sharing code across
similar layouts. Record the evidence and any revised limit here.
