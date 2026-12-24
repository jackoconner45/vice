# Stage1 compiler

The active compiler is a set of flat modules in
[compiler/src/](../../compiler/src/), with [main.vc](../../compiler/src/main.vc) as
the entry wrapper. The modules group the frontend (`loader`, `lexer`,
`parser`, `ast`, `diag`, `format`), checking (`checker`, `checkstate`,
`generics`, `traits`, `tyutil`), typed IR and analysis (`ir`, `liveness`,
`ownership`, `verify`, `lower`), code generation (`emitter`, `x86_64`,
`runtime`, `backend`, `irtext`) and command helpers (`cli`, `docgen`, `explain`,
`manifest`, `util`).
Search for the names below to follow a program through the modules. The
phases share data structures within one invocation. See the
[decision records](../decisions/index.md) for design constraints and the
[language reference](../language/reference.md) for observable behavior.

## Loading and diagnostics

`cli::run_cli` dispatches commands. `load_entry` and `load_project` in
`loader` load the entry and its import graph. The loader looks for flat
sibling files in the entry directory before bundled libraries. It
enforces manifest dependency restrictions for libraries, rejects cycles
and qualifies module names with a `$` separator. A project has a combined
`Program` and a `SourceMap`.

`lex` produces tokens and `parse` builds the syntax tree. A `Span` is a
half-open byte range in the combined source space. Each `FileSrc` retains
the file's base offset and text. `source_resolve` maps diagnostics back
to files and resolves line and column locations. Keep byte spans through
checking so labels and fixes refer to the same source as the primary error.
`format_source` has its own token formatting path.

## Checking and specialization

`check_full` in `checker` collects declarations, checks data definitions
and validates trait implementations through `traits`, including method
signatures. It saves concrete functions for later checking.
`reach_concrete` starts with `main` for `check`, `build` and `run`. For
`test`, roots are concrete top-level functions whose local names start
with `test_` across the loaded modules.

`check_func_body` processes the pending queue. Calls can add more functions
and statically selected implementation methods. Reachability here follows
references in checked bodies, independent of which branches run at runtime.
An unused body can contain a type error that goes undiagnosed. Parsing,
import resolution and declaration errors can still fail the project.
See [test roots](../../tests/compiler/cli/reach_test.vc) and
[dead functions](../../tests/compiler/cli/dead_roots.vc).

`Ty` is a recursive value. `resolve_ty` in `generics` resolves source names
and substitutes type arguments. The checker uses argument and expected types
for inference. `instantiate_func`, `instantiate_struct` and
`instantiate_enum` share a per-compilation cache keyed by kind, name and
structural type arguments. `fresh_mono_name` checks generated names for
collisions. `checkstate` holds the checker state, tables and result types
shared by checking and monomorphization. Successful checking supplies
concrete definitions and typed expressions to lowering. `check` stops
before code generation.

## Control flow and ownership

`lower` and `lower_tests` in `lower` produce an `IrProgram` (typed in `ir`)
containing layout metadata and functions. Each `IrFunc` has numbered slots
with types and cached ownership flags. Basic blocks contain three-address
instructions and end in `Jmp`, `Br`, `Ret` or `Unreachable`. Assignments and
branch results can reuse a slot. Lowering turns patterns, short-circuit
operators and `?` into control flow before ownership analysis. Closures have
separate lowered functions and capture storage.

`liveness` propagates owned slots across blocks; `ownership` performs
liveness-driven duplication, release and mutating-call handling; `verify`
contains the development verifier.

`lower_func` and `lower_lambda` run `ownership_pass`. Parameter modes from the
AST are recorded in `Ctx.func_modes` and `Ctx.inout_sigs`; calls carry a
per-argument borrow mask, borrowed parameters have non-owning slots recorded in
`IrFunc.borrowed`, and `inout` calls write updated values back to their mutable
variable arguments. General `inout` result shells are unpacked with
`unpack_struct`, which transfers owned fields without reference-count
increments and frees the shell directly. Each live owned value must have a reference to transfer or
release on every normal path.
`is_owned` includes strings, arrays, vectors, maps, structs, enums and
function values, even aggregates with only scalar fields.

1. `compute_liveness` propagates owned slot uses backwards across blocks
   until the sets stabilize, including across loop back edges.
2. `transform_inst` accounts for reads and definitions. User function calls
   consume owned arguments and returns transfer results. A final consuming
   use can take the reference. Earlier or repeated consuming uses need
   `Dup`. Nonmutating builtins borrow through `call_borrows`. Mutating calls
   have separate receiver input and output slots.
3. `Drop` releases dead definitions, unused parameters and values after a
   final borrowed use. `edge_drops` handles references that die on only
   some outgoing paths.

Normal stage1 compilation omits the IR verifier. Set `VICE_VERIFY_IR=1`
to check block, slot and instruction types plus path-sensitive ownership
after lowering. The `verify` module runs all blocks to a fixed point and
rejects invalid slot or type references, repeated consuming operands,
state mismatch at joins and loop back edges, leaked owned slots and bad
returns. Self-tests in `compiler/src/verify.vc` cover malformed IR, duplicate
arguments, branch joins, loops, closures, mutation and early returns. The
[bootstrap gate](../../scripts/bootstrap_gate.sh) enables the verifier for
the stage1 self-build, conformance and differential runs. A missing
duplication or misplaced drop can still escape golden tests in normal
compilation. Check repeated operands, loops, early exits and nested writes
in native execution. Start with the
[aggregate and early return fixture](../../tests/language/pass/v03_owned_aggregate_cow.vc)
and [coverage map](../../tests/compiler/COVERAGE.md).

## Native output and runtime

`compile_native` in `cli` uses `mktemp -d --tmpdir` for a private directory
under `TMPDIR` or `/tmp`. `backend_build` in `backend` writes GNU assembly
from `emit_asm` in `x86_64`, invokes `as --64` and links with `cc` against
libc. `emitter` holds the string, label, type-table and instruction
fragment helpers; `runtime` holds the runtime and type-operation assembly.
All instruction sources are readable GNU assembly strings; only data
directives remain. `scripts/check_asm.py` rejects encoded instruction
templates. `irtext::ir_text` serializes typed IR, which `compile_native`
writes when `build --emit=ir` requests it; `--emit=asm` copies the assembly
to the same output stem. `run` and `test` execute temporary binaries; the
test harness also accepts a case index so `vice test --json` can capture each
test separately. `build` keeps the requested output. See the
[native ABI](native-abi.md) for the calling convention, object layouts and
ownership transfer rules.

Slots hold eight-byte words. Managed objects have a reference count and
a pointer to type operations in a 16-byte header. `emit_runtime` supplies
the reference counting and allocator routines. `emit_type_funcs` emits
type-specific helpers for operations such as cloning, equality and dropping.
Runtime error stubs embed their human-readable and JSON text through the
string intern table, so duplicate stubs share one read-only string.
When a count reaches zero, cleanup can recursively release owned fields.
Very deep values can exhaust the stack.

A unique receiver can be updated in place. Shared receivers require a
copy so existing values stay unchanged. The small-object pool recycles
blocks up to 256 bytes by size class. Larger allocations use libc.
`emit_runtime` supplies reference counting, allocator and collection
helpers; string-key map lookups and scalar gets have leaf fast paths, and
bucket growth frees the replaced table. `emit_func` colors non-`f64` slots
across the five callee-saved registers using all-slot liveness for functions
with owned values or loops, coalescing compatible `Mov` copies, while other
scalar-only functions keep the top-five hot-slot selector. Signed division
and remainder by a compile-time constant positive divisor of two or more use
a Granlund-Montgomery magic multiply and shift; other divisors keep the
checked `idiv` path. Single-definition single-use
slots folded or forwarded into consumers are excluded from register weights,
avoiding unused prologue saves. Blocks are emitted in trace
order so jump and branch successors can fall through, and allocations try
inline free-list and bump paths with the slow path out of line. Owned-field
duplication increments the reference count inline instead of calling
`vice_dup`; generated drop sites inline the decrement, tagless enum matches
branch directly on the singleton pointer, constant and singleton returns are
fused into `%rax`, fixed-size drop helpers push small
objects directly onto the free list, vector push fast paths are inlined at
call sites, owned vector drop loops keep state in registers and inline small
String frees, collection element drop loops have inline fast paths, string joins
keep loop state in registers and copy short elements and single-byte
separators inline, and integer formatting inlines
small-string allocation and copies short results with an 8-byte store. Lowering inlines one
level of small pure scalar self-recursive functions; the frozen stage0 mirrors
implement the same transforms.
Two-variant enums with exactly one unit variant can omit a tag by testing
against a static unit singleton. Keep constructor, pattern test, field
offsets and type helpers consistent when changing layouts; the concrete
layouts are recorded in [the native ABI](native-abi.md).

## Performance invariants

Value semantics and copy-on-write make direct mutation of a shared
aggregate field copy it. Hot state updates in `checkstate`, `checker`,
`emitter`, `parser`, `lower`, `ownership` and `ir` therefore temporarily
detach a field through an empty buffer before mutating its local copy:
`var keys = c.sig_keys; c.sig_keys = c.empty_strs; push(keys, k);
c.sig_keys = keys;`. This gives the local variable unique ownership so the
update happens in place; `Map::new()` plays the same role for map fields.
The extra assignments and empty-buffer fields are intentional. Do not
remove them or add per-node copies without before/after compile and runtime
measurements recorded per [the maintenance guide](../development/maintenance.md),
within `./dev bench compiler` and the [compiler baseline](../../bench/results/COMPILER.md).

## Code organization review

The extraction leaves four modules above the 1,200-line review prompt:
`checker` (core expression, statement and declaration checking plus the
builtin dispatch chain), `loader` (module graph, source map and diagnostic
resolution), `lower` (one-pass AST-to-IR lowering) and `parser`
(recursive-descent grammar productions). Each is one cohesive responsibility;
`checkstate`, `generics` and `traits` were separated from `checker`, and
`verify_tests` was separated from `verify` to keep the verifier under the
review size. `check_builtin`, `lex`, `check_full`, `transform_inst` and the
assembly emitters exceed the function prompt because they are cohesive
dispatch tables, lexer/state machines or emitted assembly sources. No
standalone optimizer passes exist today; add an optimizer module only when
a pass owns its own state, rules and tests. Split a large module or function
when an independent responsibility with a clear interface appears, not
just to satisfy a line count.

## Bootstrap boundary

The [bootstrap gate](../../scripts/bootstrap_gate.sh) rebuilds the same
compiler source with frozen Rust stage0, then stage1 and stage2. It
compares the resulting stage1, stage2 and stage3 executables byte for byte
within that build. This tests convergence for the compiler input and host
toolchain. It cannot establish semantic equivalence on arbitrary programs
or reproducibility across machines. See [self-hosting](../development/self-hosting.md)
for parity checks and freeze policy.
