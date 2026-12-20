# Vice — Language Design and Roadmap

This document is the working plan for Vice: goals, design decisions, the current implemented state (v0.1–v0.6, including v0.5 self-hosting in `stage1/`), and the staged roadmap to a fast, memory-safe, self-hosted general-purpose language. Background research and prior-art comparisons live in [docs/research.md](docs/research.md); resolved decisions for v0.2–v0.6 live in [docs/decisions.md](docs/decisions.md); the pinned v0.2 surface syntax, module layout, and platform rules live in [docs/syntax.md](docs/syntax.md) (grammar in [docs/grammar.ebnf](docs/grammar.ebnf), worked sample in [examples/v02_syntax.vc](examples/v02_syntax.vc)).

**Target platform:** Linux x86_64 only through v0.5 (development, CI, bootstrap). The backend emits native x86-64 code directly; macOS/Windows are untested and unsupported until after self-hosting.

---

## 1. Vision

Vice is a general-purpose language intended to be used everywhere, with these long-term properties:

| Goal | Meaning |
|---|---|
| **Performance** | Runtime speed in the C/Rust class on non-allocation-bound workloads. |
| **Memory safety** | No use-after-free, no dangling references, no out-of-bounds by default; unsafe code is explicit and quarantined. |
| **Automatic memory management** | No manual `malloc`/`free`; the language manages lifetime. |
| **Fast compilation** | Fast feedback loops are a first-class metric, not an afterthought. |
| **Self-hosted** | The compiler is eventually written in Vice itself, with a frozen Rust bootstrap compiler. |
| **AI-agent primary audience** | Syntax is regular, explicit, and unambiguous. It only needs to be readable to humans, not ergonomic or terse. |

### Resolved tensions

- **Automatic + safe + C/Rust speed** is a genuine conflict: Rust's speed/safety comes from *manual* compiler-checked ownership; a tracing GC is automatic but gives up deterministic latency and peak memory. Resolution: **value semantics + automatic reference counting with reuse (Perceus/Koka family)**, immutable ADTs that make cycles unrepresentable, opt-in `unique` for hot paths, and an `unsafe` escape hatch. "C/Rust speed" means within a small factor of optimized C on non-cyclic code, recovering the rest with `unique`, not identical to Rust.
- **Fast compilation vs generics + optimization** is the second tension. Resolution: keep inference local, monomorphize with caching, and avoid LLVM in the default pipeline (direct native x86-64 assembly assembled by `as` and linked by `cc`; QBE/Cranelift optional later). Compile time is tracked in CI.

---

## 2. Design Principles

Aimed at machine authors (and readable enough for humans):

1. **Explicit over short.** No implicit conversions, no implicit globals, no macros or procedural codegen, no operator overloading, no null, no exceptions, no hidden control flow.
2. **Regularity.** One way to declare things, one way to call things, mandatory braces, mandatory parentheses around conditions, mandatory `;`, fixed precedence table. The grammar is published as EBNF and the parser follows it exactly.
3. **Fail loudly and structurally.** Stable error codes (`Exxxx`, never renumbered), spans with line/col, deterministic diagnostic ordering, `--json` output for tools. Warnings are deterministic and never errors by default.
4. **Strong static checks before running.** Types, exhaustiveness, mutability, uninitialized use, unused/unreachable checks all happen in `vice check`.
5. **Single toolchain binary.** `vice check|build|run|fmt|test`, one manifest (`vice.toml`), one module layout (`src/`), no plugins or build scripts.
6. **Canonical formatter.** `vice fmt` is idempotent and matches the parser's preferred form so diffs stay stable.
7. **Determinism.** No hash-order-dependent output, no GC pauses, fixed evaluation order.

---

## 3. Language Design

### 3.1 Implemented state (v0.1–v0.4, v0.6 performance)

The initial v0.1 subset below is kept for history; the compiler now also implements structs, enums/ADTs with exhaustive `match`, `Option`/`Result`/`?`, fixed arrays, `String`/`Vec<T>`/`Map<K,V>` with COW value semantics, flat modules and `use`, `vice fmt`, `vice test`, the bootstrap stdlib (`args`/`get_env`/`exit`/`run_process`/file IO/asserts), generic functions/structs/enums with worklist monomorphization and 4,096/256 limits, traits/impls with static dispatch and bounds, closures with value capture, `vice.toml`, warnings/multi-span labels/fix-its, and the v0.6 native/runtime optimizations (16-byte object headers, tagless two-variant enums and static unit singletons, small-object pool reuse, borrowed builtin arguments/ownership elision, uniqueness-based in-place mutation, and specialized drop helpers). Self-hosting (v0.5) is implemented in `stage1/`; the frozen Rust stage0 in `src/` remains the bootstrap and semantic oracle (see `docs/self-hosting.md`).

#### Historical v0.1 subset

- Top-level `fn name(param: Type, ...) -> Type { ... }`; no return type means `()`.
- `let` (immutable) and `var` (mutable) with inferred type from initializer; no annotations on locals yet.
- Types: `i64`, `f64`, `bool`, `String`, `()`.
- Statements: `let`/`var`, assignment (only to `var`, same type), `if`/`else if`/`else`, `while`, `return`, expression statements.
- Expressions: literals, variables, unary `-`/`!`, binary arithmetic/comparison/logic/equality, function calls, parentheses. No implicit conversions.
- Builtin `print` (one argument of `i64`, `f64`, `bool`, or `String`; returns `()`).
- `main()` is required, takes no params, returns `()`.
- Comments: `//` and `/* */`.
- Static checks: duplicate/missing definitions, scope and shadowing rules (no redeclaration in the same scope), immutability, argument count/types, condition must be `bool`, return type and conservative all-paths-return check.
- Backend: the checked AST is lowered to a typed three-address CFG IR (basic blocks, named slots, no SSA/phi) with explicit `Dup`/`Drop` ownership instructions, then emitted as x86-64 assembly, assembled with GNU `as`, and linked with the system linker driver (`cc` is used only as a linker; no C is generated). `vice run` compiles to a temporary native executable and executes it; `vice build` writes one.
- RC runtime: owned values (`String`, `Vec`, `Map`, arrays, structs, enums, closures) are heap objects with a compact 16-byte header `{rc, ops_ptr}` and type-specific ops tables; a small-object pool reuses freed blocks up to 256 bytes while larger objects use libc `malloc`/`free`/`realloc`. Generated helpers provide per-type `dup`/`drop`/`clone`/`eq`, COW/uniqueness (`vice_is_unique`/`vice_cow`), strings/collections/IO/process, and diagnostics. Ownership is lowered by a liveness-based pass: backward dataflow over owned slots places last-use ownership transfers, `Dup`s for earlier/repeated consuming reads, and `Drop`s at dead definitions, dead borrows, and CFG edges; non-mutating builtin arguments are borrowed. An assert-based ownership verifier rejects double drops, use-after-drop, missing dups, overwrites, and leaks at return on every lowering. COW/uniqueness mutation, tagless two-variant enums, specialized drops, and the other v0.6 optimization are implemented; static Perceus reuse specialization was not needed for the measured RC gate and its >2.0x revisit trigger is documented.
- Runtime: errors carry codes and line/col; `i64` `+ - *` wrap C-style, `/ %` are checked; division by zero or `i64::MIN / -1` is a runtime error emitted by the generated program; exit codes 0/1/2 are preserved.
- Diagnostics: shared `Diag` type, hand-written JSON serialization, up to 20 diagnostics per phase in deterministic order, parser recovery to `;`/`}`/next `fn`/EOF, and non-cascading checker recovery. Code registry in [docs/errors.md](docs/errors.md).
- CLI: `vice run <file>`, `vice build <file> [-o <out>]`, `vice check <file>` (typecheck only, silent on success), `vice --version`, and global `--json` before the subcommand; exit codes 0/1/2.

### 3.2 Target language

**Types.** Fully static, explicit at function boundaries, local inference. Bidirectional checking long-term (check against expected type, infer from expression). No subtyping, no dependent types, no effects system in the core.

- **Primitives:** `i64`, `f64`, `bool`, `String` (UTF-8, immutable), `()`.
- **Structs:** product types with value semantics.
- **Enums (ADTs):** tagged unions with exhaustive `match`.
- **No null:** `Option<T>` instead. **No exceptions:** `Result<T, E>` with `?` propagation.
- **Generics:** monomorphized; no specialization, no const generics for a long time.
- **Traits/interfaces:** Rust-like, single-parameter, no associated-type-heavy design, no coherence/orphan machinery until needed.
- **Collections:** `String`, `Vec<T>`, `Map<K, V>` in std. Semantics pinned: immutable value semantics with structural equality, RC-backed copy-on-write runtime with uniqueness-based in-place mutation; no moves/borrows/observable aliasing; mutation requires `var`; indexing is bounds-checked (`v[i]` aborts, `get(v, i)` returns `Option<T>`). Details in [docs/decisions.md](docs/decisions.md) §4; call syntax in [docs/syntax.md](docs/syntax.md).
- **Deferred:** macros/metaprogramming, operator overloading, implicit conversions, row polymorphism, reflection, concurrency model details, trait objects/dynamic dispatch, associated types, generic/blanket impls.

**Mutation and value semantics.** Structs/enums are values; immutability is the default. Mutable state is explicit (`var`). Cycles are unrepresentable in safe code: cyclic data uses arena/index handles or `unsafe`. This is the language-level lever that lets reference counting skip a cycle collector.

**Error handling.** `Result<T, E>` everywhere, `?` for propagation, no panics in normal control flow. Exhaustive `match` is mandatory.

### 3.3 Memory model (the key decision)

**Chosen model:** value semantics + automatic reference counting with reuse (Perceus/Koka, as in Roc and Lean 4), plus opt-in `unique`/`iso` for hot paths and a sanctioned `unsafe` bubble for raw pointers, FFI, and cyclic structures.

- No Rust-style borrow checking as the default (that is compiler-checked manual ownership, and it is the main source of Rust's ergonomic and compile-time cost).
- No tracing GC as the default (gives up deterministic latency, peak memory, and C-class consistency).
- RC needs no cycle collector because safe value semantics make cycles unrepresentable.

**Implementation path (the IR carries ownership explicitly from early on):**

1. **v0.1 (historical):** native x86-64 backend with a typed IR and liveness-based last-use RC initially for `String`; scalars copied. Ownership is explicit in IR (`Dup`/`Drop`) placed by a liveness pass.
2. **v0.2 (completed):** value semantics pinned; explicit `dup`/`drop` ownership and RC extended to `Vec` and aggregates.
3. **v0.3 (completed):** COW/uniqueness mutation for `Vec`/aggregates and all owned types. v0.6 later added borrowed builtin ownership elision and specialized drop helpers; static Perceus reuse remains deferred under item 4.
4. **v0.6 plan:** Perceus reuse analysis and reuse specialization, Lobster-style ownership inference/multiplicity to elide RC, opt-in `unique`; optional region analysis for hot paths and a tracing-GC design spike only if benchmarks require it. `unsafe`/`MutRef`/FFI for cyclic structures. The measured implementation (item 5) covers the ownership/drop/uniqueness/pool tier; static Perceus reuse specialization remains deferred until the >2.0x trigger.
5. **v0.6 (implemented):** measured RC gate passes on all four workloads (worst median wall ratio 1.43x C, worst peak RSS ratio 1.24x C; see `bench/RESULTS.md`). Implemented optimizations: borrowed builtin arguments and ownership elision around non-consuming calls, uniqueness fast-path in-place COW mutation, 16-byte object headers, tagless two-variant enums with static unit singletons, specialized per-type drop/clone/eq helpers, and a small-object pool/reuse allocator. Full static Perceus reuse/reuse specialization was not required to pass the gate; the documented trigger to revisit it is a regression above 2.0x or allocation-bound RC samples above 25% (decisions §2).
6. **Fallback kept open:** because ownership ops are explicit in the IR, a later backend could add a tracing GC for the heap graph without changing surface syntax. Not built now.

If profiling ever shows RC is a bottleneck on a benchmark that matters, revisit with evidence; do not add a cycle collector speculatively.

---

## 4. Compiler Architecture

### 4.1 Stage0

- **Language:** Rust, minimal dependencies (target: < 5 crates, no proc macros, no derive-heavy crates). Rust's `enum`/`match`/`Option`/`Result` fit compiler data naturally, and tooling is mature.
- The stage0 compiler is kept forever as the offline bootstrap and semantic oracle; it is not deleted after self-hosting.
- **Why not C:** hand-rolled vectors/maps/pattern matching slow development and invite bugs; C's runtime speed is irrelevant for the compiler at this stage.
- **Why not Zig:** great compile speed and C interop, but the toolchain is still unstable and the tooling ecosystem is thinner; stage0 is replaced anyway.

### 4.2 Pipeline

```
source -> lexer -> tokens -> parser -> AST -> checker (type-annotated AST) -> typed IR -> ownership/RC ops -> x86-64 asm -> as/link -> run
```

- Hand-written lexer + recursive-descent parser + Pratt precedence climbing. No parser generator. Every token and AST node carries a byte-offset `Span`; `LineIndex` resolves spans to line/col for diagnostics (decisions §8).
- AST close to source; no desugaring in the parser. `else if` is represented as a nested `if` statement in an else block.
- The checker is a separate pass; it annotates every `Expr` with its resolved `Ty` (and `Ty::Error` on failures) without rewriting the AST. `src/ir.rs` lowers the checked AST to a typed IR and inserts explicit RC `Dup`/`Drop` operations; `src/backend.rs` emits x86-64 assembly from IR.
- **IR:** `IrProgram`/`IrFunc`/`BasicBlock`/`Inst`/`Terminator` form a typed three-address CFG over basic blocks and named slots (no SSA/phi). Every slot has a `Ty`; instructions include typed constants, moves, `Dup`/`Drop`, unary/binary ops with spans, calls, and print; terminators are `Jmp`/`Br`/`Ret`. An ownership pass runs after lowering: it computes liveness over owned slots, places `Dup` for non-last-use consuming reads, transfers ownership on last use, and places `Drop` at dead definitions/borrows and on CFG edges; an assert-based ownership check inside `IrProgram::verify()` runs at lowering and enforces double-drop/use-after-drop/overwrite/return-leak invariants. Pass order: `lex -> parse -> typecheck -> IR lowering + ownership ops -> verify -> x86-64 codegen -> as/link`. Details in [docs/decisions.md](docs/decisions.md) §1 and §9.

### 4.3 Backend path

| Stage | Backend | Why |
|---|---|---|
| v0.1–v0.6 | **Typed IR + RC runtime → x86-64 assembly** (GNU `as` + system linker; implemented) | Native machine code with explicit ownership (`Dup`/`Drop`) and RC heap values; `cc` is used only as a linker driver, not to compile C. |
| v0.3 | COW/uniqueness on x86-64 (implemented for all owned types) | `is_unique`/COW mutation for `String`/`Vec`/`Map`/arrays/structs/enums. |
| v0.6 | Optimized direct x86-64 backend (implemented) | Compact headers, tagless unit/payload enums, static singletons, pool reuse, borrowed builtins, specialized drops; retained because RC gate passes. |
| Later | **QBE or Cranelift** (optional) | Faster compile than LLVM with better codegen than the current direct backend; QBE is tiny and easy to emit; a custom x86-64/AArch64 backend only if full independence is desired. |
| Not default | LLVM | Peak optimization at the cost of compile time; only if a benchmark and a compile-time budget justify it (not needed for the v0.6 gate). |

Caveats for a native backend: hand-written x86-64 codegen must be checked against ABI/alignment invariants and will need the RC/ownership pass and a runtime library as heap values arrive; LLVM/QBE/Cranelift remains optional later if benchmarks justify it.

### 4.4 Diagnostics

Current: human format `error[Exxxx]: message (at line L, col C)`; up to 20 errors per phase in deterministic source order; parser recovery to `;`, `}`, next top-level `fn`, or EOF; checker continues after bad statements/functions without cascading errors; `--json` (global flag before the subcommand) emits one JSON object per line on stderr with `{severity, code, message, line, col, end_line, end_col, notes}`; runtime stdout is untouched; exit 0 ok / 1 compile or runtime error / 2 usage or IO. Registry: [docs/errors.md](docs/errors.md).

Implemented in v0.4: optional multi-span `labels`, deterministic `warning` severity (unreachable-statement warning `E0313`), and optional `fixits` (missing-semicolon insertion) as backward-compatible additions to the v0.1 JSON shape.

---

## 5. Tooling

- CLI: `vice run <file>`, `vice check <file>`, `vice build <file>`, `vice fmt`, `vice test`, `vice --version`; exit codes 0/1/2. All are implemented (v0.6), including program args for `run`, manifest-aware no-arg commands, and global `--json` before the subcommand.
- Compile-time budget (CI-gated; medians on a pinned `ubuntu-24.04` runner via `scripts/compile_budget.sh --check` in `.github/workflows/ci.yml`; full table in [docs/decisions.md](docs/decisions.md) §5): active ceilings target the bootstrapped stage1 compiler — stage1 self-check ≤500 ms, stage1 self-build ≤5 s, `vice check hello.vc` ≤25 ms, `vice build hello.vc` ≤150 ms, 5k-LOC corpus check ≤250 ms / build ≤1.0 s, `vice test` golden suite ≤2.0 s. Regressions fixed in the same PR or the table is updated with owner approval.
- Manifest `vice.toml`, module layout `src/`, explicit imports (no globs), semantic versioning.
- Built-in test runner with snapshot-friendly output so agents can self-check without external frameworks.
- Published `docs/grammar.ebnf` matching the parser; canonical formatter is the parser's preferred form.
- LSP: deferred until the language stabilizes.

---

## 6. Roadmap

### v0.1 — complete
- CLI: `vice run <file>`, `vice check <file>` (typecheck only, never executes `main`), `vice --version`, and global `--json` (NDJSON diagnostics on stderr, program stdout untouched); exit codes 0/1/2.
- Full loop: lexer → parser → checker → typed IR + RC ownership ops → x86-64 native backend, core subset from §3.1, `hello.vc`; `vice build <file> [-o out]` emits a native executable and `vice run` compiles then executes it (interpreter removed).
- Diagnostics: shared `Diag` (severity, code, message, line/col span, notes), hand-written JSON serializer, ≤20 errors per phase in deterministic order, parser recovery to `;`/`}`/next `fn`/EOF, non-cascading checker recovery.
- Tests: 11 inline integration tests, CLI tests (usage, missing file, check, `--version`, `--json`), golden harness in `tests/golden/` (pass, type errors, multiple errors, parse recovery, JSON snapshot, check doesn't execute `main`).
- Docs: [docs/errors.md](docs/errors.md) and [docs/grammar.ebnf](docs/grammar.ebnf) now cover the implemented v0.4 surface and diagnostics additions.
- Typed IR (`src/ir.rs`) with explicit RC `Dup`/`Drop` and runtime helpers for heap-allocated immutable `String`, plus an IR verifier.
- v0.1 deliberately shipped only this scalar/string subset; v0.2–v0.6 added the language features and optimizations described above.

### v0.2 — language core (implemented)
- Surface syntax per [docs/syntax.md](docs/syntax.md) and [docs/grammar.ebnf](docs/grammar.ebnf): free functions + `Type::func` constructors (no methods), qualified enum variants, statement `match` in parens, mandatory braces/`;`, trailing commas allowed. Overflow rule: `i64` `+ - *` and unary `-` wrap; `/ %` abort on zero/overflow.
- Flat modules: sibling `<mod>.vc` files next to the entry file, `use foo::{a, b};` (explicit only, no globs), no `pub` until v0.4, cycles rejected; entry file defines `main`.
- `struct`, `enum` (ADTs), exhaustive `match`, `Option`/`Result`, `?` propagation; fixed arrays `[T; N]`.
- `String`/`Vec<T>` semantics per [decisions §4](docs/decisions.md): immutable values, structural equality, mutation requires `var`, checked indexing (`v[i]` aborts, `get(v, i)` returns `Option`), no moves/borrows in the checker.
- `Map<K, V>` with `String`/`i64` keys and deterministic (insertion) order; `String` byte-oriented ops (`len`, `byte_at`, checked `slice`, comparisons, `to_i64`/`to_f64`, `join`, `to_string`).
- Type-annotated locals (`let x: T = ...`); expected-type checking lets `let v: Vec<i64> = Vec::new();` and `Map<String, i64> = Map::new();` infer their type arguments.
- Compile-time budget gate starts here (using the v0.1 `vice check`).
- Minimal stdlib from [decisions §6](docs/decisions.md): console `print`/`eprint`, `read_file`/`write_file`/`remove_file`, `assert`/`assert_eq`.

### v0.3 — native execution, memory foundations, and tooling (implemented)
- Harden the native x86-64 backend: typed IR, ownership/RC lowering (`dup`/`drop`/`is_unique`) for `String`/`Vec`/aggregates, and a small runtime for allocation/printing/checked operations.
- Typed three-address CFG IR (no SSA/phi) with a liveness pass inserting exactly `dup`/`drop`; consuming-call convention; assert-based IR verifier in tests. Reuse analysis, drop specialization, and borrow inference deferred to v0.6.
- `vice fmt`; remaining stdlib from [decisions §6](docs/decisions.md) (`args`, `get_env`, `exit`, `run_process` so a self-hosted compiler can invoke `cc`, `vice test` with `fn test_*` discovery).
- Compile-speed budget script + CI gate from [decisions §5](docs/decisions.md); RC benchmark suite (`list_sum`, `string_build`, `tree_fold`, `mut_loop`) as a non-gating smoke check.

### v0.4 — expressiveness, manifest, and diagnostics (implemented)
- Bidirectional inference; monomorphized generics via whole-program worklist cache keyed on `(generic name, canonical concrete type args)`, reachable roots only (unreachable functions/impls/generic instantiations are neither checked nor emitted), hard error at 4,096 total / 256 per generic definition; no dictionary passing, no persistent cache ([decisions §3](docs/decisions.md)).
- Traits/interfaces (implemented in the language and stage1 compiler; stage1's own source does not use them, and `Map` keys stay `String`/`i64` in stage1 source).
- Closures (implemented in the language and stage1 compiler; stage1's own source does not use them), `vice.toml` manifest, manifest-aware `vice build`.
- Tighten compile budgets where actuals are comfortably below ceilings; extend diagnostics with multi-span labels, warnings, and fix-its.

### v0.5 — self-hosting (implemented in `stage1/`)
- `stage1/` is a complete Vice-written compiler targeting the same native backend and runtime, with the full v0.6 language surface and CLI.
- Bootstrap chain verified: stage0 builds stage1 → stage1 builds stage2 → stage2 builds stage3; stage1, stage2, and stage3 are byte-identical (`scripts/bootstrap_gate.sh`).
- Stage1 is the development line. Stage0 stays in the repo only as the frozen offline bootstrap and semantic oracle at tag `stage0-freeze`; any approved semantic baseline change requires explicit user approval, a documented update to stage0, and moving the tag (see [docs/self-hosting.md](docs/self-hosting.md)).
- Remaining post-fixpoint features (traits, closures, cycle handling, macros, optimizer passes, incremental compilation, LSP) are not used in the bootstrap compiler's own source even where the language and stage1 compiler support them.

Bootstrapping feature order: primitives/IO → functions/control flow → structs + enums + match → arrays/strings → modules/imports → generics. Stage1 implements the full v0.6 language surface (including traits and closures) so it can compile arbitrary v0.6 programs, but its own source avoids traits and closures and keeps `Map` keys to `String`/`i64`. Pitfalls to watch: host/target integer width mismatch, relying on host map/string semantics, nondeterministic iteration order, forgetting stage1 needs good diagnostics to debug itself.

### v0.6 — performance and optimization (implemented)
- RC gate: run the four benchmarks (`list_sum`, `string_build`, `tree_fold`, `mut_loop`) against hand-written C at `cc -O2`, wall time + peak RSS via `bench/gate.py` (`perf_counter` wall medians and `/usr/bin/time` peak RSS); pass at ≤2.0× C. 2–3× triggers, in order: inferred borrows/ownership elision for non-escaping params and locals, Perceus reuse analysis + reuse specialization, verify the uniqueness in-place path on `mut_loop`. >3× after those (or RC >25% of samples) triggers an owner-reviewed tracing-GC design spike only ([decisions §2](docs/decisions.md)).
- Perceus reuse and multiplicity analysis; Lobster-style ownership elision; opt-in `unique`; drop specialization; iterative drop for very deep values if needed.
- Cranelift/QBE or custom backend only if benchmarks and the compile-time budget justify it.
- `unsafe`, raw pointers, C FFI; package/ecosystem policy decided after fixpoint.

### Post-v0.6 — deferred (not scheduled)
Trait objects/dynamic dispatch, associated types, const generics, specialization, `unsafe`/FFI, package/registry policy, incremental/separate compilation, LSP, macOS/Windows/AArch64 support, static Perceus reuse specialization (revisit on >2.0x C or >25% RC profile), and any QBE/Cranelift or tracing-GC spike only under the documented triggers in [docs/decisions.md](docs/decisions.md).

---

## 7. Resolved Decisions and Remaining Risks

All seven open questions from the planning pass are resolved in [docs/decisions.md](docs/decisions.md); that file is the working spec for v0.2–v0.6. Items originally marked assumptions (thresholds, limits, CI provider) are now measured/enforced as recorded in decisions §2/§5 and `bench/RESULTS.md`.

| Question | Decision | Details |
|---|---|---|
| Ownership lowering in IR | Typed three-address CFG over basic blocks/named slots, no SSA/phi; exactly `dup x` / `drop x`, liveness-based, after typecheck/IR lowering and before native codegen; consuming-call convention; last-use ownership transfer. Implemented: borrowed builtin arguments/ownership elision, uniqueness fast-path COW mutation, specialized per-type drop/clone/eq helpers, tagless two-variant enums/static unit singletons, compact headers, mobile small-object pool reuse. Static Perceus reuse specialization deferred unless the measured >2.0x trigger fires. Assert-based IR verifier runs at lowering and in tests. | decisions §1, §2, §9 |
| RC overhead gate | Four workloads (`list_sum`, `string_build`, `tree_fold`, `mut_loop`) vs hand-written C at `cc -O2`; wall time + peak RSS via `bench/gate.py`. Pass ≤2.0× C; 2–3× enters the v0.6 optimization tier; >3× after optimizations triggers an owner GC design spike (not implementation). | decisions §2 |
| Generics compile cost | Whole-program monomorphization worklist keyed on `(generic name, canonical concrete type args)`, reachable roots only (unreachable functions/impls/generic instantiations produce no diagnostics or code), in-memory cache; hard error at 4,096 total / 256 per generic definition. No dictionary passing, no persistent cache. | decisions §3 |
| `String`/`Vec` semantics | Immutable value semantics with structural equality; RC-backed COW runtime with uniqueness-based in-place mutation; no moves/borrows/observable aliasing; mutation requires `var`; checked indexing (`v[i]` aborts, `.get` returns `Option`). | decisions §4 |
| Compile-time budget | Medians on a pinned Linux runner, CI-gated; active ceilings in `scripts/compile_budget.sh` target bootstrapped stage1: stage1 self-check ≤500 ms / self-build ≤5 s, `vice check hello` ≤25 ms, `vice build hello` ≤150 ms, 5k-LOC check ≤250 ms / build ≤1.0 s, `vice test` golden suite ≤2.0 s. All pass; frozen stage0 is built only as the offline bootstrap prerequisite. Regressions fixed in the same PR or ceilings updated with owner approval. | decisions §5 |
| Stdlib scope | Bootstrap builtins: `Option`/`Result`, `String`, `Vec`, `Map` (`String`/`i64` keys, deterministic insertion order), `print`/`eprint`, file read/write/remove, `args`/`get_env`/`exit`, `run_process`, `assert`/`assert_eq`, `fn test_*` discovery. Post-v0.6 bundled libraries live in `libs/` and install to `~/.vice/libs/`: `math`, `io`, `string`, `fs`, `path`, `time`, `random`, `os`, `collections`, `convert`; `vice.toml` accepts `[deps]` names (no versions/registry yet). | decisions §6 |
| Surface growth policy | Six-point gate: named bootstrap/milestone need, long-term goal fit, compile-time cost, memory-model cost, exit/deferral plan, grammar/tests/docs. Default DEFER; owner approval required; accepted/deferred/rejected decisions recorded in decisions.md. | decisions §7 |

### Remaining risks

- **Surface decisions locked:** syntax, call style, module layout, overflow rule, and Linux x86_64 target are pinned in [docs/syntax.md](docs/syntax.md); grammar in [docs/grammar.ebnf](docs/grammar.ebnf); golden sample in [examples/v02_syntax.vc](examples/v02_syntax.vc). Changes after v0.2 start follow the growth gate (decisions §7).
- **Ownership pass correctness** is the main technical risk (use-after-free or leak bugs if liveness/edge-drop insertion is wrong); the assert-based IR ownership verifier runs on every lowering and in tests.
- **Recursive `drop`** can overflow the stack on very deep values; current benchmarks use bounded depths; iterative drop remains a documented option if hit.
- **RC gate** passes on all four workloads (worst median wall ratio 1.43x C, worst peak RSS ratio 1.24x C; `bench/RESULTS.md`). Static Perceus reuse specialization remains the documented next step only if a workload exceeds 2.0x C or RC profiling exceeds 25%.
- **Measured/enforced numbers**: the 2× RC gate is measured and passed (`bench/RESULTS.md`); 4,096/256 monomorphization limits are implemented with `E0801`/`E0802` unit tests; compile ceilings are enforced by `scripts/compile_budget.sh` on GitHub Actions `ubuntu-24.04`.
- **COW and by-value indexing** can surprise on large aggregates and copy `T` on `v[i]`; accepted for bootstrap, revisit with references/borrows post-v0.6.
- **Byte-oriented `String` APIs and `String`/`i64`-only `Map` keys** are intentional bootstrap tradeoffs, not a final stdlib design.
- **Stage0 freeze policy:** stage1 is the development line; frozen Rust stage0 is the offline bootstrap and semantic oracle only. Any approved semantic change requires updating the stage0 baseline and moving `stage0-freeze`; the gate enforces the freeze.
