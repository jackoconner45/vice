# Vice — Language Design and Roadmap

This document is the working plan for Vice: goals, design decisions, the current v0.1 state, and the staged roadmap to a fast, memory-safe, self-hosted general-purpose language. Background research and prior-art comparisons live in [docs/research.md](docs/research.md); resolved decisions for v0.2–v0.6 live in [docs/decisions.md](docs/decisions.md); the pinned v0.2 surface syntax, module layout, and platform rules live in [docs/syntax.md](docs/syntax.md) (grammar in [docs/grammar.ebnf](docs/grammar.ebnf), worked sample in [examples/v02_syntax.vc](examples/v02_syntax.vc)).

**Target platform:** Linux x86_64 only through v0.5 (development, CI, bootstrap). C99 output is kept portable in principle, but macOS/Windows are untested and unsupported until after self-hosting.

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
- **Fast compilation vs generics + optimization** is the second tension. Resolution: keep inference local, monomorphize with caching, and avoid LLVM in the default pipeline (C backend compiled by `cc`; QBE/Cranelift optional later). Compile time is tracked in CI.

---

## 2. Design Principles

Aimed at machine authors (and readable enough for humans):

1. **Explicit over short.** No implicit conversions, no implicit globals, no macros or procedural codegen, no operator overloading, no null, no exceptions, no hidden control flow.
2. **Regularity.** One way to declare things, one way to call things, mandatory braces, mandatory parentheses around conditions, mandatory `;`, fixed precedence table. The grammar is published as EBNF and the parser follows it exactly.
3. **Fail loudly and structurally.** Stable error codes (`Exxxx`, never renumbered), spans with line/col, deterministic diagnostic ordering, `--json` output for tools. Warnings are deterministic and never errors by default.
4. **Strong static checks before running.** Types, exhaustiveness, mutability, uninitialized use, unused/unreachable checks all happen in `vice check`.
5. **Single toolchain binary.** `vice check|build|run|fmt|test|doc`, one manifest (`vice.toml`), one module layout (`src/`), no plugins or build scripts.
6. **Canonical formatter.** `vice fmt` is idempotent and matches the parser's preferred form so diffs stay stable.
7. **Determinism.** No hash-order-dependent output, no GC pauses, fixed evaluation order.

---

## 3. Language Design

### 3.1 Current v0.1 subset (implemented)

- Top-level `fn name(param: Type, ...) -> Type { ... }`; no return type means `()`.
- `let` (immutable) and `var` (mutable) with inferred type from initializer; no annotations on locals yet.
- Types: `i64`, `f64`, `bool`, `String`, `()`.
- Statements: `let`/`var`, assignment (only to `var`, same type), `if`/`else if`/`else`, `while`, `return`, expression statements.
- Expressions: literals, variables, unary `-`/`!`, binary arithmetic/comparison/logic/equality, function calls, parentheses. No implicit conversions.
- Builtin `print` (one argument of `i64`, `f64`, `bool`, or `String`; returns `()`).
- `main()` is required, takes no params, returns `()`.
- Comments: `//` and `/* */`.
- Static checks: duplicate/missing definitions, scope and shadowing rules (no redeclaration in the same scope), immutability, argument count/types, condition must be `bool`, return type and conservative all-paths-return check.
- Runtime: tree-walking interpreter; errors carry codes and line/col; `i64` `+ - *` wrap C-style, `/ %` are checked; division by zero is a runtime error.
- Diagnostics: shared `Diag` type, hand-written JSON serialization, up to 20 diagnostics per phase in deterministic order, parser recovery to `;`/`}`/next `fn`/EOF, and non-cascading checker recovery. Code registry in [docs/errors.md](docs/errors.md).
- CLI: `vice run <file>`, `vice check <file>` (typecheck only, silent on success), `vice --version`, and global `--json` before the subcommand; exit codes 0/1/2.

### 3.2 Target language

**Types.** Fully static, explicit at function boundaries, local inference. Bidirectional checking long-term (check against expected type, infer from expression). No subtyping, no dependent types, no effects system in the core.

- **Primitives:** `i64`, `f64`, `bool`, `String` (UTF-8, immutable), `()`.
- **Structs:** product types with value semantics.
- **Enums (ADTs):** tagged unions with exhaustive `match`.
- **No null:** `Option<T>` instead. **No exceptions:** `Result<T, E>` with `?` propagation.
- **Generics:** monomorphized; no specialization, no const generics for a long time.
- **Traits/interfaces:** Rust-like, single-parameter, no associated-type-heavy design, no coherence/orphan machinery until needed.
- **Collections:** `String`, `Vec<T>`, `Map<K, V>` in std. Semantics pinned: immutable value semantics with structural equality, RC-backed copy-on-write runtime with uniqueness-based in-place mutation; no moves/borrows/observable aliasing; mutation requires `var`; indexing is bounds-checked (`v[i]` aborts, `get(v, i)` returns `Option<T>`). Details in [docs/decisions.md](docs/decisions.md) §4; call syntax in [docs/syntax.md](docs/syntax.md).
- **Deferred:** closures (not needed for bootstrap), macros/metaprogramming, operator overloading, implicit conversions, row polymorphism, reflection, concurrency model details.

**Mutation and value semantics.** Structs/enums are values; immutability is the default. Mutable state is explicit (`var`). Cycles are unrepresentable in safe code: cyclic data uses arena/index handles or `unsafe`. This is the language-level lever that lets reference counting skip a cycle collector.

**Error handling.** `Result<T, E>` everywhere, `?` for propagation, no panics in normal control flow. Exhaustive `match` is mandatory.

### 3.3 Memory model (the key decision)

**Chosen model:** value semantics + automatic reference counting with reuse (Perceus/Koka, as in Roc and Lean 4), plus opt-in `unique`/`iso` for hot paths and a sanctioned `unsafe` bubble for raw pointers, FFI, and cyclic structures.

- No Rust-style borrow checking as the default (that is compiler-checked manual ownership, and it is the main source of Rust's ergonomic and compile-time cost).
- No tracing GC as the default (gives up deterministic latency, peak memory, and C-class consistency).
- RC needs no cycle collector because safe value semantics make cycles unrepresentable.

**Implementation path (the IR carries ownership explicitly from early on):**

1. **v0.1:** no ownership machinery; scalars are copied. Heap values in the interpreter use a process-lifetime arena/bump allocator (leak until exit), which is safe and fast.
2. **v0.2:** define value semantics in the spec; lower explicit `dup`/`drop` ownership operations into the IR even if an interpreter ignores them.
3. **v0.3:** Perceus-style last-use `drop` insertion only (consuming-call convention, liveness pass, assert-based IR verifier); runtime switches to libc `malloc`/`free`. Reuse analysis, drop specialization, and borrow inference are deferred.
4. **v0.6:** Perceus reuse analysis and reuse specialization, Lobster-style ownership inference/multiplicity to elide RC, opt-in `unique`; optional region analysis for hot paths and a tracing-GC design spike only if benchmarks require it. `unsafe`/`MutRef`/FFI for cyclic structures.
5. **Fallback kept open:** because ownership ops are explicit in the IR, a later backend could add a tracing GC for the heap graph without changing surface syntax. Not built now.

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
source -> lexer -> tokens -> parser -> AST -> checker -> typed AST -> (later) IR -> backend -> run
```

- Hand-written lexer + recursive-descent parser + Pratt precedence climbing. No parser generator. Every token and AST node carries line/col (byte spans later if needed).
- AST close to source; no desugaring in the parser. `else if` is represented as a nested `if` statement in an else block.
- The checker is a separate pass; the interpreter walks the AST directly (values carry their own runtime tag, so no type annotations are needed in the AST).
- **IR:** introduced with the first codegen backend: typed three-address CFG over basic blocks and named slots, no SSA/phi nodes. Exactly two ownership instructions, `dup %x` and `drop %x`, inserted by a liveness pass after typecheck and IR lowering, before C99 codegen; owned values use a consuming-call convention. An assert-based IR verifier checks ownership invariants in tests. Pass order: `lex -> parse -> typecheck -> IR lowering -> ownership pass -> (verifier) -> C99 codegen -> cc`. Details in [docs/decisions.md](docs/decisions.md) §1.

### 4.3 Backend path

| Stage | Backend | Why |
|---|---|---|
| v0.1 | Tree-walking interpreter | Prove the whole loop first; no optimization concerns. |
| v0.3 | **C99 source generation**, compiled with `cc` | Portable, universally available, very fast compiler; C compilers own the optimization work; generated code is debuggable; the runtime (libc `malloc`/`free` RC allocator, strings, RC ops, print) is plain C. The v0.1–v0.2 interpreter's leak-until-exit arena stays interpreter-only. |
| Later | **QBE or Cranelift** (optional) | Faster compile than LLVM with better codegen than `cc -O0`; QBE is tiny and easy to emit; a custom x86-64/AArch64 backend only if full independence is desired. |
| Not default | LLVM | Peak optimization at the cost of compile time; only if a benchmark and a compile-time budget justify it. |

Caveats: C-as-IR makes precise stack maps hard (relevant only if a tracing GC is ever chosen) and makes tail calls awkward; neither is on the v0.1–v0.4 path.

### 4.4 Diagnostics

Current (v0.1): human format `error[Exxxx]: message (at line L, col C)`; up to 20 errors per phase in deterministic source order; parser recovery to `;`, `}`, next top-level `fn`, or EOF; checker continues after bad statements/functions without cascading errors; `--json` (global flag before the subcommand) emits one JSON object per line on stderr with `{severity, code, message, line, col, end_line, end_col, notes}`; runtime stdout is untouched; exit 0 ok / 1 compile or runtime error / 2 usage or IO. Registry: [docs/errors.md](docs/errors.md).

Planned: multi-span labels/primary_span shape, warning severities in normal builds, fix-its later.

---

## 5. Tooling

- CLI: `vice run <file>`, `vice check <file>`, `vice build <file>`, `vice fmt`, `vice test`, `vice --version`; exit codes 0/1/2. v0.1 implements `run`, `check`, `--version`, and the global `--json` flag (before the subcommand); `build`/`fmt`/`test` start in v0.3.
- Compile-time budget (CI-gated from v0.2; medians on a pinned `ubuntu-24.04` runner via `scripts/compile_budget.sh --check` in `.github/workflows/ci.yml`; full table in [docs/decisions.md](docs/decisions.md) §5): stage0 clean release ≤10 s (v0.3) / ≤15 s (v0.5), incremental ≤1.5 s / ≤3 s, `vice check hello.vc` ≤50 ms, `vice build hello.vc` ≤250 ms, 5k-LOC corpus check ≤500 ms / build ≤3 s (v0.5: `stage1/` check ≤1.0 s / build ≤5 s), `vice test` ≤10 s. Regressions fixed in the same PR or the table is updated with owner approval.
- Manifest `vice.toml`, module layout `src/`, explicit imports (no globs), semantic versioning.
- Built-in test runner with snapshot-friendly output so agents can self-check without external frameworks.
- Published `docs/grammar.ebnf` matching the parser; canonical formatter is the parser's preferred form.
- LSP: deferred until the language stabilizes.

---

## 6. Roadmap

### v0.1 — complete
- CLI: `vice run <file>`, `vice check <file>` (typecheck only, never executes `main`), `vice --version`, and global `--json` (NDJSON diagnostics on stderr, program stdout untouched); exit codes 0/1/2.
- Full loop: lexer → parser → checker → interpreter, core subset from §3.1, `hello.vc`.
- Diagnostics: shared `Diag` (severity, code, message, line/col span, notes), hand-written JSON serializer, ≤20 errors per phase in deterministic order, parser recovery to `;`/`}`/next `fn`/EOF, non-cascading checker recovery.
- Tests: 11 inline integration tests, CLI tests (usage, missing file, check, `--version`, `--json`), golden harness in `tests/golden/` (pass, type errors, multiple errors, parse recovery, JSON snapshot, check doesn't execute `main`).
- Docs: [docs/errors.md](docs/errors.md) registry for E0001–E0602; `docs/grammar.ebnf` notes the implemented v0.1 subset.
- Deliberately no optimization, no GC/RC, no structs/enums.

### v0.2 — language core
- Surface syntax per [docs/syntax.md](docs/syntax.md) and [docs/grammar.ebnf](docs/grammar.ebnf): free functions + `Type::func` constructors (no methods), qualified enum variants, statement `match` in parens, mandatory braces/`;`, trailing commas allowed. Overflow rule: `i64` `+ - *` and unary `-` wrap; `/ %` abort on zero/overflow.
- Flat modules: sibling `<mod>.vc` files next to the entry file, `use foo::{a, b};` (explicit only, no globs), no `pub` until v0.4, cycles rejected; entry file defines `main`.
- `struct`, `enum` (ADTs), exhaustive `match`, `Option`/`Result`, `?` propagation; fixed arrays `[T; N]`.
- `String`/`Vec<T>` semantics per [decisions §4](docs/decisions.md): immutable values, structural equality, mutation requires `var`, checked indexing (`v[i]` aborts, `get(v, i)` returns `Option`), no moves/borrows in the checker.
- `Map<K, V>` with `String`/`i64` keys and deterministic (insertion) order; `String` byte-oriented ops (`len`, `byte_at`, checked `slice`, comparisons, `to_i64`/`to_f64`, `join`, `to_string`).
- Type-annotated locals (`let x: T = ...`); expected-type checking lets `let v: Vec<i64> = Vec::new();` and `Map<String, i64> = Map::new();` infer their type arguments.
- Compile-time budget gate starts here (using the v0.1 `vice check`).
- Minimal stdlib from [decisions §6](docs/decisions.md): console `print`/`eprint`, `read_file`/`write_file`/`remove_file`, `assert`/`assert_eq`.

### v0.3 — native execution and memory foundations
- Direct C99 backend + plain C runtime (libc `malloc`/`free`, strings, RC `dup`/`drop`/`is_unique`, print). The leak-until-exit arena stays interpreter-only.
- Typed three-address CFG IR (no SSA/phi) with a liveness pass inserting exactly `dup`/`drop`; consuming-call convention; assert-based IR verifier in tests. Reuse analysis, drop specialization, and borrow inference deferred to v0.6.
- `vice fmt`; remaining stdlib from [decisions §6](docs/decisions.md) (`args`, `get_env`, `exit`, `run_process` so a self-hosted compiler can invoke `cc`, `vice test` with `fn test_*` discovery).
- Compile-speed budget script + CI gate from [decisions §5](docs/decisions.md); RC benchmark suite (`list_sum`, `string_build`, `tree_fold`, `mut_loop`) as a non-gating smoke check.

### v0.4 — expressiveness
- Bidirectional inference; monomorphized generics via whole-program worklist cache keyed on `(DefId, canonical concrete type args)`, reachable roots only, hard error at 4,096 total / 256 per generic definition; no dictionary passing, no persistent cache ([decisions §3](docs/decisions.md)).
- Traits/interfaces (not needed in stage1 source; `Map` keys stay `String`/`i64` through v0.5).
- Closures (if bootstrap allows), `vice.toml` manifest, `vice build` producing binaries.
- Tighten compile budgets where actuals are comfortably below ceilings; extend diagnostics with multi-span labels, warnings, and fix-its.

### v0.5 — self-hosting
- Write `stage1/` compiler in Vice for the bootstrap subset, targeting the same C backend and runtime.
- Bootstrap chain: stage0 builds stage1 → stage1 builds stage2 → fixpoint check (stage1 and stage2 produce identical output for the compiler's own source).
- Stage0 stays in the repo as the frozen oracle.
- Keep out of bootstrap until fixpoint: traits, closures, cycle handling, macros, optimizer passes, incremental compilation, LSP.

Bootstrapping feature order: primitives/IO → functions/control flow → structs + enums + match → arrays/strings → modules/imports → generics → (traits and closures probably never in the bootstrap; stage1 keeps `Map` keys to `String`/`i64` and avoids traits entirely). Pitfalls to watch: host/target integer width mismatch, relying on host map/string semantics, nondeterministic iteration order, forgetting stage1 needs good diagnostics to debug itself.

### v0.6+ — performance and independence
- RC gate: run the four benchmarks (`list_sum`, `string_build`, `tree_fold`, `mut_loop`) against hand-written C at `cc -O2`, wall time + peak RSS via hyperfine; pass at ≤2.0× C. 2–3× triggers, in order: inferred borrows/ownership elision for non-escaping params and locals, Perceus reuse analysis + reuse specialization, verify the uniqueness in-place path on `mut_loop`. >3× after those (or RC >25% of samples) triggers an owner-reviewed tracing-GC design spike only ([decisions §2](docs/decisions.md)).
- Perceus reuse and multiplicity analysis; Lobster-style ownership elision; opt-in `unique`; drop specialization; iterative drop for very deep values if needed.
- Cranelift/QBE or custom backend only if benchmarks and the compile-time budget justify it.
- `unsafe`, raw pointers, C FFI; package/ecosystem policy decided after fixpoint.

---

## 7. Resolved Decisions and Remaining Risks

All seven open questions from the planning pass are resolved in [docs/decisions.md](docs/decisions.md); that file is the working spec for v0.2–v0.6. Items marked assumptions (thresholds, limits, CI provider) need owner sign-off before the relevant milestone locks them in.

| Question | Decision | Details |
|---|---|---|
| Ownership lowering in IR | Typed three-address CFG over basic blocks/named slots, no SSA/phi; exactly `dup x` / `drop x`, liveness-based, after typecheck/IR lowering and before C99; consuming-call convention; last-use ownership transfer only. Reuse, drop specialization, borrow inference deferred. Assert-based IR verifier in tests. | decisions §1 |
| RC overhead gate | Four workloads (`list_sum`, `string_build`, `tree_fold`, `mut_loop`) vs hand-written C at `cc -O2`; wall time + peak RSS via hyperfine. Pass ≤2.0× C; 2–3× enters the v0.6 optimization tier; >3× after optimizations triggers an owner GC design spike (not implementation). | decisions §2 |
| Generics compile cost | Whole-program monomorphization worklist keyed on `(DefId, canonical concrete type args)`, reachable roots only, in-memory cache; hard error at 4,096 total / 256 per generic definition. No dictionary passing, no persistent cache. | decisions §3 |
| `String`/`Vec` semantics | Immutable value semantics with structural equality; RC-backed COW runtime with uniqueness-based in-place mutation; no moves/borrows/observable aliasing; mutation requires `var`; checked indexing (`v[i]` aborts, `.get` returns `Option`). | decisions §4 |
| Compile-time budget | Medians on a pinned Linux runner, CI-gated from v0.3: stage0 clean release ≤10 s / incremental ≤1.5 s, `vice check hello` ≤50 ms, `vice build hello` ≤250 ms, 5k-LOC check ≤500 ms / build ≤3 s, `vice test` ≤10 s; v0.5: `stage1/` check ≤1.0 s / build ≤5 s. Regressions fixed in the same PR or ceilings updated with owner approval. | decisions §5 |
| Stdlib scope | Only what stage1 needs: `Option`/`Result`, `String`, `Vec`, `Map` (`String`/`i64` keys, deterministic insertion order), `print`/`eprint`, file read/write/remove, `args`/`get_env`/`exit`, `run_process` (for invoking `cc`), `assert`/`assert_eq`, `fn test_*` discovery. No packages, registry, or build scripts before v0.5. | decisions §6 |
| Surface growth policy | Six-point gate: named bootstrap/milestone need, long-term goal fit, compile-time cost, memory-model cost, exit/deferral plan, grammar/tests/docs. Default DEFER; owner approval required; accepted/deferred/rejected decisions recorded in decisions.md. | decisions §7 |

### Remaining risks

- **Surface decisions locked:** syntax, call style, module layout, overflow rule, and Linux x86_64 target are pinned in [docs/syntax.md](docs/syntax.md); grammar in [docs/grammar.ebnf](docs/grammar.ebnf); golden sample in [examples/v02_syntax.vc](examples/v02_syntax.vc). Changes after v0.2 start follow the growth gate (decisions §7).
- **Ownership pass correctness** is the main technical risk (use-after-free or leak bugs if liveness/edge-drop insertion is wrong); the assert-based IR verifier must run in tests from v0.3.
- **Recursive C `drop`** can overflow the stack on very deep values; v0.3 benchmarks use bounded depths; iterative drop is a v0.6 option if hit.
- **RC baseline without reuse** will be slower than final Perceus; the v0.6 gate, not early tuning, decides how much to invest.
- **Numbers are assumptions**: the 2× threshold, 4,096/256 monomorphization limits, and CI ceilings are pending measurement and owner sign-off; the assumed CI runner is GitHub Actions `ubuntu-24.04`.
- **COW and by-value indexing** can surprise on large aggregates and copy `T` on `v[i]`; accepted for bootstrap, revisit with references/borrows post-v0.6.
- **Byte-oriented `String` APIs and `String`/`i64`-only `Map` keys** are intentional bootstrap tradeoffs, not a final stdlib design.
- **Owner sign-off still needed** on the assumptions before v0.3 locks them in.
