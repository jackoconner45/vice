# Agent ergonomics proposals

Vice targets machine authors. This page records design proposals that improve
the agent authoring loop: how many edits an agent needs per verified outcome,
and how easily it can reach fast code without performance expertise. Implemented
items are marked; the rest are proposals that must justify their cost under the
[surface policy checklist](../decisions/surface.md).

The current language already has the right foundation: explicit types,
deterministic diagnostics, no null or exceptions, value semantics and
copy-on-write. The proposals below extend that foundation instead of replacing
it. See the [language reference](reference.md) for current behavior and the
[diagnostics](errors.md) and [CLI](../cli.md) pages for the existing interfaces.

## Evaluation frame

An agent works in edit-check-run loops. Four properties dominate:

- **Truthful feedback.** A successful `check` must mean the whole program is
  well formed, or the limitation must be explicit and avoidable.
- **Machine-readable discovery.** Agents need signatures, types and docs as
  data, not as prose or source files to search.
- **Local reasoning.** State, aliasing and evaluation order must be visible at
  the call site.
- **Reachable performance.** The obvious program should be close to the fast
  program. Otherwise agents produce correct code that misses performance
  targets and cannot diagnose why.

## 1. Truthful checking

### 1.1 Whole-project checking: `vice check --all`

`check`, `build` and `run` follow reachability from `main`. An unused function
can contain a type error and still pass, as recorded in the
[reference](reference.md#what-gets-checked). The compiler is fast because of
this choice, but it creates a silent failure: an agent can verify a refactor
and leave half the file broken.

**Implemented.** `vice check --all` reaches every non-generic function body in
the loaded modules, and `--deny-warnings` fails the command when it reports a
warning. The reachable-only default remains for compile speed. Generic
functions are still checked only at the concrete types used.

- Blocker: an agent cannot trust a green check after moving or editing code
  that is temporarily unreachable.
- Effect: no grammar or semantics change; only a command mode.
- Cost: checking every loaded body at the concrete types already instantiated
  should stay inside the compile budget. Measure against the recorded
  [compiler baseline](../../bench/results/COMPILER.md) before accepting.
- Alternative rejected: checking dead bodies lazily on edit requires
  incremental state and a sidecar cache, which the
  [tooling decision](../decisions/tooling.md) defers.
- Tests: extend the dead-function and reachability fixtures in
  `tests/compiler/cli/`; keep the unused-generic fixture behavior explicit.

### 1.2 Holes: `todo("reason")`

Agents edit large programs in steps. Today a half-finished function must be
given a plausible return value before the file type-checks, which hides the
unfinished work and invites copy-paste mistakes.

**Implemented.** `todo("reason")` typechecks as any type and reports the
reason in an `E0413` warning during `vice check`. `vice build`, `vice run` and
`vice test` reject a hole, and `--deny-warnings` turns the warning into exit 1.

```text
fn load_config(path: String) -> Result<Config, String> {
    let text = read_file(path)?;
    return todo("decode config");
}
```

- Blocker: multi-step edits cannot compile until every intermediate branch is
  complete.
- Effect: one builtin expression, no keyword, no grammar ambiguity. The value
  is polymorphic and never exists at runtime.
- Cost: small checker addition; `build` and `run` must reject it, so lowering
  never sees a hole. Add a diagnostic code and a warning fixture.
- Risk: a hole that survives into production. Mitigation: `check` warns,
  `build` errors, and `--deny warnings` fails CI. Do not allow holes in
  library code consumed by others without a warning.

## 2. Machine-readable interfaces

### 2.1 Versioned diagnostic schema

**Implemented.** `vice --json=1` adds `"schema":1` as the first field of every
diagnostic object, including runtime errors from programs built or run with
that flag. The remaining fields are `severity`, `code`, `message`, `line`,
`col`, `end_line`, `end_col`, `notes` and optional `labels` and `fixits`.
Plain `--json` keeps the unversioned object so stage0 and stage1 remain
byte-identical under the bootstrap gate. Snapshots in
`tests/diagnostics` cover individual messages; conformance checks cover the
schema prefix.

- Blocker: agents parse diagnostics by pattern matching today; a field that
  changes silently breaks tooling.
- Cost: documentation and snapshot tests; no compiler behavior change.

### 2.2 `vice explain CODE`

**Implemented.** `vice explain [--json] CODE` prints the documented summary
for a code and the anchor for its section in [diagnostics](errors.md). It
covers every published code, plus the reserved internal and historical codes.
The JSON form is `{"schema":1,"code","summary","docs"}`. Unknown codes exit 2.

- Blocker: repeated agent mistakes after a terse message.
- Cost: a table from code to explanation, checked against
  [diagnostics](errors.md). No grammar or checker change.

### 2.3 `vice doc --json` and symbol queries

**Implemented for declarations.** `vice doc [--json]` lists function, struct,
enum, trait and implementation declarations with names, signatures, declared
types, source locations and module grouping. The JSON object is versioned with
`schema: 1`. It reads the loaded program without type checking, so it covers
unreachable and generic declarations as written.

The [tooling decision](../decisions/tooling.md) defers broader symbol and type
queries until a consumer appears. Agents are that consumer. Remaining work is
resolved and inferred types beyond declared signatures and doc comments.

- Blocker: discovering a standard-library API currently requires reading
  `libs/` source, which consumes an agent's context and invites invented
  function names.
- Effect: query only; no syntax or semantics change.
- Cost: the checker already holds declaration, signature and type tables.
  Version the schema and add query tests against a small project and the
  bundled libraries.
- Revisit condition: a measured agent workflow that needs inferred types or
  doc comments beyond the declaration index.

### 2.4 Structured test and benchmark output

**Implemented.** `vice test --json` reports test names, status, durations and
captured output. Each test runs in its own process, so stdout and stderr are
captured separately and all tests still run after a failure. The schema 1
object is
`{"schema":1,"tests":[{"name":"test_x","status":"passed","duration_ms":N,"stdout":"","stderr":""}],"passed":N,"failed":N}`;
any failing test exits 1. Compile and signature diagnostics use schema 1 JSON
on stderr. `vice bench --json` invokes the checkout's existing
`bench/gate.py --json` harness and emits a schema 1 object containing the
environment fields and per-workload median/min/max wall time, peak RSS,
ratios and pass status. It requires a checkout root and uses the invoking
compiler for benchmark builds.

- Cost: output plumbing in `cli`; reuse the existing benchmark harness.

### 2.5 Generated-code inspection: `--emit=asm|ir`

**Implemented.** `vice build ... --emit=asm` retains readable GNU assembly
next to the output as `<output>.s`; `--emit=ir` writes the typed IR as
`<output>.ir`. The flags can repeat or combine as `--emit=asm,ir`, and
invalid values exit 2. The IR text lists function signatures, slot types,
blocks, instructions and terminators. No codegen change.

### 2.6 Agent RPC: `vice serve` (deferred)

A long-lived JSON request/response process could serve check, type, format,
test and symbol requests with warm state. Defer until the interfaces above are
stable and process startup or repeated parsing is measured as the bottleneck.
LSP is editor-shaped; agents need request/response semantics.

## 3. Syntax that removes agent error classes

These proposals add grammar surface. Under the
[surface policy](../decisions/surface.md), each needs owner approval and a
bootstrap need. The need here is concrete: these constructs are where
agent-authored programs most often fail to compile or fail at runtime.

### 3.1 `for` over ranges and collections

Hand-written index loops are where off-by-one and bounds accidents live:
`while (i < len(v)) { ... v[i] ... }`. They also hide loop bounds from
optimization.

```text
for i in 0..n { ... }
for x in values { ... }
for (key, value) in map { ... }
```

- Blocker: index arithmetic in generated code.
- Effect: a regular statement that lowers to the existing loop blocks. Fixed
  evaluation order is unchanged: ranges evaluate once, collections are
  borrowed for the loop body. Iteration order over a `Map` follows its entry
  order, which is already deterministic.
- Cost: parser, checker and lowering work; enables bounds-check elimination
  through a canonical induction variable.
- Alternative: `for i in 0..n` only, with collection iteration in the library.
  The language form is preferable because it exposes the bounds to codegen.

### 3.2 Named and default arguments

```text
write_file(path: target, contents: body);
slice(text, start: 1, end: 4);
```

Multi-argument builtins and library calls are a known failure mode for
machine authors: argument order is invisible in the callee signature.
Defaults must be compile-time constants and are resolved at the call site.

- Cost: parser and checker changes; no new runtime representation. Names are
  resolved during checking to positional form.
- Tradeoff: the reference must define shadowing and duplicate-name rules. Do
  not add keyword arguments that change evaluation order.

### 3.3 String interpolation and raw or multiline strings

Agents generate SQL, HTML, JSON, shell commands and paths.

```text
let query = "SELECT * FROM {table} WHERE id = {id}";
let pattern = r"C:\tmp\{literal}";
let body = """
multi-line text
""";
```

- Effect: interpolation desugars to the existing concatenation or formatting
  path; raw strings disable escapes; multiline strings preserve newlines and
  require no indentation stripping beyond a documented rule.
- Cost: lexer primarily; the checker sees the desugared expression.
- Risk: keep interpolation regular. `{}` contains an expression in the same
  grammar as the surrounding code, and `{{` escapes a literal brace.

### 3.4 `defer`

```text
let listener = net_tcp_listen(host, port)?;
defer net_tcp_close(listener);
```

- Blocker: sockets, files and terminal state leak on early return. The bundled
  libraries expose explicit close functions, and agents forget them.
- Effect: scope-exit execution in reverse declaration order, after the
  return value is evaluated. Deterministic and visible at the call site.
- Cost: lowering to a cleanup block on every exit path; the ownership pass
  already emits drops at exits.
- Risk: a deferred call that captures mutable state. Restrict the expression
  to calls whose arguments are immutable and already live at the declaration.

### 3.5 `?` for `Option`

`?` unwraps `Result` only. Absence handling falls back to `match` scaffolding
everywhere. Extend `?` to `Option<T>` in functions returning `Option<U>`,
returning `None` on absence. The error-type rule for `Result` is unchanged.

- Cost: small checker change; the lowering already has branch-and-return
  support for `Result`.

## 4. Cost-visible performance

### 4.1 Parameter effects: `borrow`, `own`, `inout`

**Implemented.** Uniqueness is inferred by default; annotations let authors
state transfer intent visibly in the signature:

```text
fn sort(inout v: Vec<i64>) { ... }        // mutate the caller's value in place
fn hash(borrow text: String) -> i64 { ... } // borrow, never retain
fn consume(own name: String) { ... }      // transfer ownership
```

`borrow` keeps caller ownership and rejects moving or retaining the value
(`E0205`); `own` states the ordinary consuming transfer; `inout` requires a
mutable variable argument and writes the final value back, including early
returns, multiple `inout` parameters and non-unit results. `inout` parameters
are mutable bindings; closure parameter effects are rejected (`E0114`). These
are transfer annotations, not references: no lifetime appears in the signature,
and no alias can escape. Lowering tracks borrowed arguments per call, marks
borrowed parameter slots non-owning and returns updated `inout` values through
the existing value-transfer ABI. The default remains inferred.

### 4.2 Optimizer passes, in measured payoff order

The current gap is concentrated in scalar loops. A `compute_loop` comparison
shows `% 2147483647` emitted as `cqto; idiv` with overflow guards, loop
temporaries spilled to the stack, and the divisor rematerialized each
iteration. The tracked result is recorded in
[COMPUTE.md](../../bench/results/COMPUTE.md); keep that figure as the
reference and re-record only on a quiet host.

1. Constant-divisor strength reduction for signed `%` and `/`.
2. Loop-invariant hoisting and removal of rematerialized constants.
3. Register coloring for scalar-only loops; it currently applies to functions
   with owned slots.
4. Bounds-check elimination driven by canonical `for` induction variables.
5. Small-function inlining and an `#[inline]` hint; escape analysis for
   non-escaping aggregates.
6. Reference-count elision for `own` and `inout` values.

Each pass must preserve deterministic output, the bootstrap fixpoint and the
compile budget, and must add native regression cases to
`tests/language/pass/` or `tests/regression/`.

**Implemented for `own` and `inout` transfers.** Ordinary `own` calls and
single unit-returning `inout` calls already consume and return ownership
without duplicate/release churn when the caller does not retain the value.
Multi-parameter or non-unit `inout` results use an IR `unpack_struct`
operation: owned fields move out of the temporary result shell without
reference-count increments and the bare shell is freed directly, avoiding
duplicate/release pairs and per-field drop loops.

**Evaluated and removed or deferred.** Loop-invariant constant hoisting (#2),
canonical-loop bounds-check elimination (#4), and small-function
inlining/`#[inline]` (#5) were measured as regressions and removed.
Scalar-replacement escape analysis (#5) improved its benchmark and passed
tests but changed compiler self-build codegen, so it cannot land without the
approved stage0 baseline refresh. Full measurements and revisit conditions are
in [optimizer experiment outcomes](../decisions/optimizer-experiments.md).

## 5. Library surface for agent workloads

The largest practical gap is data interchange and text building. Proposed
order:

1. `json`: encode and decode, with typed decoding over the value model.
2. `StringBuilder` or a byte buffer. `String` is immutable, so repeated `+`
   concatenation is quadratic.
3. Collection helpers: deterministic map iteration, sorting, `find`, `replace`,
   `trim` and `split` on strings.
4. `http` client helpers over the existing request/response parser.
5. `log` and flag parsing for command-line tools.
6. Atomic file writes, temporary directories, and additional hashing beyond
   SHA-1.
7. Structured concurrency: `spawn` and `join` with message passing. Value
   semantics makes message copies safe by construction; no shared mutable
   state is introduced.

Each library addition follows the [library scope](../decisions/surface.md#library-scope)
rules and needs library tests plus a documentation entry.

## 6. Protected non-goals

Do not add, even for agent convenience: user macros or procedural code
generation, operator overloading, implicit conversions, `null`, exceptions,
tracing garbage collection, shared mutable aliasing, nondeterministic
iteration or diagnostics, or a default borrow checker. These remove the local
reasoning that makes agent-generated code reviewable.

## 7. Sequencing

**Phase A — truthful feedback and discovery (completed).** `check --all`,
`todo`, the versioned JSON schema, `explain`, `doc --json`, structured test and
benchmark output, and `--emit`. No grammar change; immediate effect on every
agent loop.

**Phase B — syntax that removes bug classes.** `for` over ranges and
collections, named and default arguments, interpolation and raw strings,
`defer`, and `Option` `?`. Each needs an owner decision and a stage0 subset
check.

**Phase C — cost-visible performance.** `borrow`, `own` and `inout` are
implemented, and reference-count elision for `inout` result shells is
implemented. The other optimizer passes were evaluated and removed or deferred
pending an approved stage0 baseline refresh; see the
[optimizer experiment outcomes](../decisions/optimizer-experiments.md).

## 8. Open questions

- What does `check --all` cost on the compiler self-check and on a
  multi-module project? Acceptance depends on the measured delta.
- Do named arguments need defaults at all, or is naming enough?
- Should `for` borrow collections for the body, or require an explicit
  iteration function to keep the grammar smaller?
- Which concurrency model fits value semantics: threads with messages, or
  deterministic tasks? This remains open in the [roadmap](../../ROADMAP.md).
