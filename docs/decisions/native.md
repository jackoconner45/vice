# Native output and bootstrap

**Superseded on 2026-12-19.** The tree interpreter provided early execution
but could not exercise native storage and calling conventions. The proposed
C99 target would have mapped slots to C locals and delegated code generation
to a host C compiler. [Direct native output](#direct-native-output)
replaced both paths.

## Direct native output

**Accepted.** Use one Linux x86-64 backend for builds, runs and tests.
Generating assembly directly keeps the compilation path short and avoids
a dependency on a C frontend or LLVM. The compiler owns instruction
selection, calling conventions, runtime helpers and platform assumptions.
The host supplies an assembler, linker driver and libc. See the
[native ABI](../architecture/native-abi.md) for the calling convention,
object layouts and ownership transfers.

Revisit when a supported platform needs a different target or measured
code quality justifies another backend within the
[compile budget](performance.md). Preserve native execution coverage.

## Stage0 baseline update for optimized codegen and runtime

**Accepted for v0.7.** The accumulated execution and memory optimizations in
`compiler/src/` change emitted instructions, object layouts, the calling
convention and runtime helper bodies: compact headers for `String` and
user-defined enums, the 80-byte `Map` with hash buckets, System V register
arguments, `%rsp`-relative frames with callee-saved scalar slots, typed
full-drop wrappers, inline allocation fast paths and peephole codegen.
Frozen stage0 is the byte-parity oracle, so the maintainer approved
refreshing it. `src/ir.rs` and `src/backend.rs` now implement the same
layout, codegen and runtime behavior; the `stage0-freeze` tag moved to that
commit and the pin in `scripts/fetch_stage0.sh` was updated. The full
bootstrap fixpoint (`stage1 == stage2 == stage3`), conformance, differential
parity and full verification pass. Future baseline changes still require the
[approval process](../development/self-hosting.md#changing-the-baseline).

## Stage0 baseline update for iterative destruction

**Accepted for v0.7.** Reliable deep destruction requires the runtime drop
routine emitted into every program to use the explicit object queue and
drain loop instead of recursive payload calls. That changed compiler-emitted
runtime code, so the frozen Rust stage0 backend (`src/backend.rs`) was
updated in the same approved change to emit the same `vice_drop` template
and the two drop-state data words. The `stage0-freeze` tag moved to that
approved commit and the pin in `scripts/fetch_stage0.sh` was updated.
The bootstrap fixpoint (`stage1 == stage2 == stage3`) and the deep-list
regression were re-verified. Future baseline changes still require the
[approval process](../development/self-hosting.md#changing-the-baseline).

## Stage0 baseline update for constant division and scalar-loop coloring

**Accepted for v0.7.** Signed `i64` division and remainder by a compile-time
constant positive divisor of two or more now emit a Granlund-Montgomery
magic multiply and shift with sign correction instead of `cqto; idiv`.
Runtime divisors and divisors of zero or one keep the existing checked path,
including `E0601` for a zero divisor and the minimum integer with -1.
Scalar-only functions containing a loop now use the same liveness register
coloring as owned-value functions, so loop temporaries stay in callee-saved
registers instead of stack slots. Both transforms change emitted instructions
for the compiler source, so frozen stage0 was refreshed in the same approved
update: `src/backend.rs` implements the same magic generation, constant-slot
analysis and coloring decision, the `stage0-freeze` tag moved to the refresh
commit and the pin in `scripts/fetch_stage0.sh` was updated. The full
bootstrap fixpoint (`stage1 == stage2 == stage3`), conformance, differential
parity and full verification pass. Paired CPU measurements put the
`compute_loop` workload at 1.10x C, down from 3.45x. Future baseline changes
still require the [approval process](../development/self-hosting.md#changing-the-baseline).

## Stage0 baseline update for execution and memory optimizations

**Accepted for v0.7.** Further execution and memory work changed compiler
output: non-`f64` slots may use callee-saved registers, stack frames only
cover stack-resident slots, owned-slot functions use liveness interference
coloring with `Mov` copy coalescing, single-definition single-use slots
folded or forwarded into consumers are excluded from register weights,
direct singleton-pointer branches for
tagless enum matches, direct `%rax` constant/singleton returns, inline typed
drop checks and fixed-size free-list pushes
in drop helpers, allocation slow paths sit out of line,
vector push (including call-site fast paths), registerized vector drop loops
with inline small String frees, collection drop loops, registerized short
string-join copies and short integer-string allocation/copies use inline fast
paths, string-key map lookup/get use leaf
fast paths, map bucket growth frees the
replaced bucket table, block layout follows a trace order to expose
fallthrough, owned-field reference duplication is inlined at generated call
sites, and lowering inlines one level of small pure scalar self-recursion.
Because these change emitted instructions and generated runtime helpers for
the compiler source, frozen stage0 was refreshed in the same approved update.
`src/backend.rs` and `src/ir.rs` now implement the same behavior; the
`stage0-freeze` tag moved to the refresh commits and the pin in
`scripts/fetch_stage0.sh` was updated. The full
bootstrap fixpoint (`stage1 == stage2 == stage3`), conformance, differential
parity and full verification pass. Future baseline changes still require
the [approval process](../development/self-hosting.md#changing-the-baseline).

## Stage0 baseline update for codegen and runtime cleanup

**Accepted for v0.7.** Further execution and memory improvements changed
compiler output: template-based self-recursive scalar inlining under a
bounded 256-block/512-instruction budget (up to four levels), direct
register/stack `Mov` instructions and `MakeStruct`/`MakeEnum` field stores,
dead unit-result store elision, constant `Div`/`Rem` divisor folding and
direct remainder stores, small-function early-return shrink-wrapping with
tagless singleton drops, `Unary(Not)` branch fusion, bump-first inline
object allocation with a cold free-list fallback, short-key string hash
fast paths, two-digit `i64` string formatting, and unreachable-block
pruning. Frozen stage0 was refreshed in the same approved update:
`src/backend.rs` and `src/ir.rs` implement the same codegen and lowering
behavior, the `stage0-freeze` tag moved to the refresh commit and the pin in
`scripts/fetch_stage0.sh` was updated. The full bootstrap fixpoint
(`stage1 == stage2 == stage3`), conformance, differential parity and full
verification pass. Future baseline changes still require the
[approval process](../development/self-hosting.md#changing-the-baseline).

## Stage0 baseline update for execution and memory optimization pass

**Accepted for v0.7.** The optimization pass changed emitted instructions,
runtime helpers and ownership fast paths: constant-bound simple loops,
affine recurrences, guarded modular/Mersenne loops and push-fill loops are
unrolled with cloned per-iteration slots and batched inline vector pushes
(`push4` for owned elements, `push8` for scalars); straight-line enum
construction batches bump allocation through the pool cursor; signed
constant division and remainder use strength reduction and Mersenne folding;
a sixth callee-saved register, direct boolean/compare branches, set-to-load
forwarding and consuming-destructure fast paths shorten hot code; large
vectors use aligned hugepage-backed buffers with tuned growth thresholds,
specialized fast drops and cached free heads; string-key map lookup, insert
and raw get-match fusion use an epoch-validated entry-pointer cache; and
string formatting/join paths use fixed-digit conversion, interned small
string tables and unrolled short-part copies. Because these change emitted
instructions and generated runtime helpers for the compiler source, frozen
stage0 was refreshed in the same approved update. `src/backend.rs` and
`src/ir.rs` implement the same codegen, lowering and runtime behavior; the
`stage0-freeze` tag moved to the refresh commit and the pin in
`scripts/fetch_stage0.sh` was updated. The full bootstrap fixpoint
(`stage1 == stage2 == stage3`), conformance, differential parity and full
verification pass. Future baseline changes still require the
[approval process](../development/self-hosting.md#changing-the-baseline).

## Stage0 baseline update for scalar-struct escape analysis

**Accepted for v0.7.** Lowering now scalar-replaces local structs whose
fields are all `i64`, `f64` or `bool` and whose uses are limited to field
loads, stores, drops and value copies. Escaping aggregates keep their normal
layout. Because compiler source contains optimizable scalar structs, the
transform changes stage1 output and requires the approved frozen-stage0
refresh. `src/ir.rs` mirrors the pass before ownership lowering, the
`stage0-freeze` tag moved to the refresh commit and the pin in
`scripts/fetch_stage0.sh` was updated. The full bootstrap fixpoint
(`stage1 == stage2 == stage3`), conformance, differential parity and full
verification pass.

## Self-hosting

**Accepted in v0.5.** Keep Rust stage0 frozen for offline bootstrap and
behavioral comparison. Develop the compiler in Vice. This keeps one
active implementation and a stable starting point, at the cost of
restricting compiler source to what the bootstrap can compile.

Require byte-identical stage1 through stage3 compiler executables and
separate parity tests. See [compiler architecture](../architecture/compiler.md)
for the scope of the comparison. Reopen the baseline only with explicit
approval under the [freeze policy](../development/self-hosting.md).
