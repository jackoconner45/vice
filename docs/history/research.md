# Historical research and prior art

These notes predate the implementation. They preserve the original proposals
and tradeoffs. See the [compiler overview](../architecture/compiler.md) for
the native backend and the [decision records](../decisions/index.md) for the
choices that replaced the interpreter and C99 proposals.

Scope: recommendations for a general-purpose language "Vice" (AI-agent author population, eventual self-hosting, automatic + safe memory management, C/Rust-class speed later, fast compile, v0.1 = no optimization, prove source → run). Cited URLs are for key claims; unmarked bullets are researcher synthesis/inference.

## TL;DR recommendations

| Area | v0.1 | Later |
|---|---|---|
| Frontend | Hand-written lexer + recursive descent + Pratt expressions; every AST node has a span | Same forever; grammar published as EBNF; canonical formatter |
| Diagnostics | Stable `Vxxxx` codes, spans, `--json`, parse recovery to statement boundaries, deterministic ordering | Same; add fix-its |
| Types | Explicit on signatures; local inference; primitives + functions; enums/match added v0.2 | Bidirectional checking, generics (monomorphized), traits/interfaces, no null (Option), no exceptions (Result) |
| Memory | Bump/arena allocator, never free (leak for process lifetime) | v0.2–0.3 value semantics + Perceus-style RC with reuse; later uniqueness/region analysis to elide RC. Do **not** make Rust-style borrow checking the default |
| Stage0 language | Rust, minimal deps, no proc macros | Frozen as bootstrap forever |
| Backend | Tree-walking interpreter over typed AST | Bytecode VM → C99 codegen (`cc`) → optional Cranelift/QBE/LLVM for speed |
| Bootstrap | — | v0.5-ish: Vice compiles its own subset; stage1==stage2 fixpoint hash |

---

## 1. Frontend

**Recommendation: hand-written lexer + recursive-descent parser + Pratt precedence-climbing for expressions, in one file per phase, zero parser-generator dependency.**

- Production compilers (GCC, Clang, rustc, Go, V8, TypeScript) use hand-written recursive descent, mainly for error recovery and contextual diagnostics; LR/LL generators make good errors and recovery much harder [Bour & Pottier, LRgrep 2026](https://cambium.inria.fr/~fpottier/publis/bour-pottier-lrgrep-2026.pdf), [survey of major languages](https://news.ycombinator.com/item?id=28258945). Parser generators buy little for a from-scratch general-purpose grammar and add a tool dependency to the toolchain.
- Grammar itself should be small, deterministic, and explicitly published as EBNF in `docs/language/grammar.ebnf`. Reserve keywords once; avoid context-sensitive syntax (e.g., don't allow `x` to be both type and value without a clear rule).
- **AST shape for v0.1:** plain Rust enums, no visitor framework. `Span { file: FileId, lo: u32, hi: u32 }` on every node plus a line-index table for line/col. Keep the AST close to source (no desugaring in parser).
- **IR shape for v0.1:** none. Interpreter walks the typed AST directly. Only introduce an IR when codegen arrives (v0.3), and keep it a small SSA-ish or three-address CFG form so the memory-management choice can be made/revised there.
- **Diagnostics for AI agents:**
  - Stable numeric codes (`E0001` etc.), never renumbered; message includes expected vs. found and the grammar rule name.
  - Machine-readable `--json` output: `{severity, code, message, primary_span, labels, notes}`, one JSON object per line or array. rustc already emits JSON diagnostics for tools [rustc JSON guide](https://rust-lang.github.io/rustc-guide/diag.html).
  - Deterministic ordering (sort by file id, then offset; never iterate hash maps in emission order).
  - Parse recovery: panic to `;`/newline/`}`/next item, emit one error per recovery point, cap at N errors. Typechecker: collect all errors in a function, don't stop at the first; v0.1 may stop after the first phase with errors.
  - No warnings-as-errors by default; exit codes: 0 ok, 1 compile error, 2 usage/IO.

## 2. Type system

**Recommendation: fully static, explicit at function boundaries, local inference. v0.1: primitives + functions + if/while. v0.2: enums (ADTs) + exhaustive `match`, then generics, then traits.**

- Bidirectional type checking (check against expected type, infer from expression) is the right long-term core: it keeps inference local and predictable, and composes with generics/return-type inference [bidirectional overview](https://lobste.rs/s/tx4s9v/opinion_on_what_s_good_general_purpose), [example constrained use](https://docs.clarolang.com/generics/generic_return_type_inference/generic_return_type_inference.generated_docs.html). Full Hindley–Milner inference is not worth its error-message quality on a language written by agents; explicit annotations everywhere except locals.
- **Sum types over exceptions.** `enum`/tagged unions + exhaustive `match` from early on; error handling is `type Result<T, E> = Ok(T) | Err(E)` with `?`-style propagation. No exceptions, no null (`Option<T>`). This is what Rust, Roc, Gleam, Swift do; it also matches how AI agents reason about control flow locally [Gleam FAQ](https://gleam.run/frequently-asked-questions).
- **Generics:** monomorphized (Rust-style) is simplest semantically and fastest at runtime, but costs compile time and code size. Alternative: type-erasure/dictionary passing for interfaces. Recommendation: monomorphize v0.4; keep an eye on compile time; no specialization, no const generics for a long time.
- **Traits/interfaces:** defer to v0.4; start with single-parameter typeclasses or Rust-like traits, no associated-type-heavy design, no coherence edge cases, no orphan-rule machinery until needed.
- **Defer:** subtyping, lifetimes in syntax, dependent types, effects, operator overloading, implicits, macros/metaprogramming, row polymorphism. (Macros are "hidden magic" and hurt the AI-agent goal.)
- **Null/undefined:** absent by construction. Uninitialized variables are a compile error.
- **Coercions:** none. `as` casts are explicit and partial (checked narrowing). One numeric conversion rule, no implicit int widening.
- **Strings/arrays:** `String` (UTF-8, immutable) and a growable `Vec<T>` in std; no implicit slicing/copy traps. Reference semantics should be decided in v0.2 with the memory model (see §3); value semantics for structs/enums is the simplest fit with RC.

## 3. Memory management — the key decision

**Honest comparison for these goals (automatic + memory-safe + C/Rust speed + fast compile):**

| Approach | Automatic? | Handles cycles | Runtime cost | Compile cost | Fit for Vice |
|---|---|---|---|---|---|
| Tracing GC (Go-style) | Yes | Yes | Throughput hit + latency spikes; peak memory ~2x heap; needs precise stack maps | Low | Safe fallback; weakens "C speed" and FFI/embedded |
| Sweep/RC + cycle collector | Yes | Yes (CC) | RC + CC overhead, complexity | Low | Acceptable, but CC is a whole subsystem |
| Perceus RC + reuse (Koka, Roc, Lean 4) | Yes (given no cyclic values) | No (must disallow cycles) | Close to tracing GC in benchmarks; reuse is the trick; mutation-heavy code pays inc/dec | Medium (inserts drop at last use) | **Best default** |
| Compile-time RC ownership (Lobster) | Yes | No | Near-zero RC for most values | Medium (flow-sensitive analysis) | Good as an optimization tier on top of RC |
| Ownership/borrow checking (Rust) | Not really — programmer manages ownership/annotations | Yes | Zero runtime cost | High (NLL, lifetimes) | Not automatic enough; famous friction; agent-hostile errors |
| Linear types (Austral) | Yes for memory, but explicit consume/free is manual-ish | N/A | Zero | Very low (simple checker) | Too restrictive as default; good for FFI/resources |
| Regions/lifetime inference (Vale) | Mostly | No | Low with static regions, else gen-checks | Medium–high | Interesting later; unproven at scale |

- Perceus inserts `drop` at last use, inserts `dup` only when a value appears in multiple branches, and performs reuse analysis so `drop`+`alloc` in the same constructor collide into in-place reuse; paper claims competitive with state-of-the-art tracing GC [Perceus PLDI'21](https://dl.acm.org/doi/10.1145/3453483.3454032), [PDF](https://www.microsoft.com/en-us/research/wp-content/uploads/2021/06/perceus-pldi21.pdf). Production evidence in Koka, Roc, Lean 4 [Koka/Roc summary](https://tamnd.github.io/brain/research/memory-management/runtime/02_roc_rc_reuse).
- Roc gets away with RC without a cycle collector by making cyclic data unrepresentable: immutable ADTs, no mutation-in-place of recursive references [Roc design note](https://langdev.stackexchange.com/a/195), [Roc langref](https://roc-lang.org/fast). This is the crucial language-level lever: **value semantics + immutability disallow cycles for free**, so RC needs no cycle collector.
- Lobster shows a middle ground: single-owner inference on the AST, refcount only where analysis fails, no borrow-checker-visible lifetimes to the programmer [Lobster memory management](https://aardappel.github.io/lobster/memory_management.html), [notes](https://stillbrook.dev/articles/lobster-borrows-the-argument).
- Rust-style ownership is the odd one out on "automatic": the compiler proves safety but the programmer must restructure code around it; complaints are widespread and the ergonomic cost lands directly on a machine author that cannot feel the pain and just retries blindly [HN discussion](https://news.ycombinator.com/item?id=44618535), [compile-time discussion](https://docs.bswen.com/blog/2026-02-20-rust-compilation-slow-fix-it). As a first-class language rule it conflicts with "automatic allocation/management".

**Recommended model:** value semantics with automatic RC + reuse (Koka/Roc family), plus opt-in `unique`/`iso` uniqueness for hot paths, with a sanctioned `unsafe`/raw-pointer/FFI bubble. Not borrow checking by default, not a tracing GC by default, not linear types.

**v0.1:** don't implement any of it. Use a process-lifetime arena/bump allocator (no free). It is memory-safe, automatic in the trivial sense, and fast; it just leaks until exit, which is fine for a language with no long-running server story yet.

**Migration path (and why it's cheap):**
1. v0.1: arena, interpreter. Values are copied/moved by the interpreter's own rules.
2. v0.2: define value semantics in the spec (structs/enums are values, no interior mutable cycles, `List<T>` is a standard immutable/COW value or a uniquely-owned handle). Implement RC in the runtime as explicit `dup`/`drop` calls lowered from the typed AST/IR — not hidden in the interpreter. This is the key IR decision: **make ownership operations explicit in the IR from the start**, even when the v0.1 interpreter ignores them.
3. v0.3–0.4: Perceus-style last-use `drop` insertion and reuse analysis in a lowering pass; a cycle is impossible by type rules; add a `MutRef<T>`/array escape hatch only under `unsafe`.
4. v0.5+: add Lobster-style ownership inference/uniqueness to elide RC for local values; optionally a region system for hot paths, learned from Vale's static-region work [Vale regions](https://vale.dev/blog/zero-cost-borrowing-regions-overview).
5. If profiling ever shows RC is the bottleneck in a benchmark the owner cares about, the explicit-IR design lets a later backend add a tracing GC for the heap graph without changing surface syntax. Keep that door open; don't build it now.

If the owner instead insists cycles must be natural (mutable linked lists, graphs) *and* no annotations: the honest answer is a tracing GC as default (Go proves "fast enough for most systems code"), and the "C/Rust speed" goal becomes aspirational only for GC-free subsets. Recommend not choosing that; use `unsafe`/index handles (arena + indices, like ECS) for cyclic structures.

## 4. Compiler implementation language (stage0)

**Recommendation: Rust, minimal dependency set.**

- Why Rust over C: sum types + `match` + `Option`/`Result` are the natural shape of a compiler (tokens, AST, types, diagnostics), with no manual memory bugs in the compiler itself; `cargo test`, `serde` for JSON diagnostics, `ariadne`/`codespan` for rendering are mature, and one binary can be built with `cargo build --release`.
- Why not C: hand-rolled vectors/maps, no pattern matching, error-prone string handling, slower to write; C's speed advantage is irrelevant at v0.1.
- Why not Zig: excellent compile speed and C interop, but the toolchain is still unstable and the ecosystem for tooling (JSON, CLI, testing) is thinner; also risks duplicating Zig's own platform churn. Rust's stage0 will be rewritten away anyway by self-hosting.
- Mitigate Rust compile time: no proc-macro crates, no `serde_derive` at first (hand-write a tiny JSON emitter), keep dependency count < ~5, workspace per phase. Clean builds of a small Rust compiler are seconds-to-tens-of-seconds.
- Stage0 is kept forever as the offline bootstrap (Go kept Go 1.2→1.3→1.4 as a chain [Go 1.3 compiler overhaul](https://go.dev/s/go13compiler); Zig kept a C++ stage1 for years and eventually deleted it [Zig goodbye C++](https://ziglang.org/news/goodbye-cpp)). Plan for the same: `bootstrap/` contains the Rust compiler and a `Makefile`/`justfile`.

## 5. Backend strategy and path to native

**v0.1: tree-walking interpreter over typed AST.**
v0.2: bytecode VM is optional; if the goal is "run quickly later" the interpreter is fine until codegen exists.
v0.3: **direct C99 source generation** (one `.c` file per module, `cc -O0` for dev, `-O2` for release). Rationale: C is a portable, universally available, and *very fast* compiler; C compilers already have the optimization work; generated C is debuggable with gdb; the runtime (allocator, strings, RC ops, print) is plain C; and "fast compilation" is preserved better than with LLVM (Rust/Zig/Gleam experiences show debug builds dominated by toolchain cost, not the frontend [QBE/Cranelift comparison](https://www.tekstache.com/wiki/compilers-languages/llvm)).
- IR: keep a small typed three-address/CFG IR between typechecking and backend; explicit `dup`/`drop` owned-value ops live here.
- Later: swap or augment the backend with **Cranelift** or **QBE** for faster compile + better code than `cc -O0` without LLVM's compile-time cost [Cranelift performance/compile-time notes](https://cranelift.dev), [QBE](https://c9x.me/compile/). Cranelift's codegen is ~10–20% off LLVM at a fraction of compile time (various benchmarks; [Cranelift README](https://github.com/bytecodealliance/cranelift)). Use LLVM only if peak optimization is needed and the compile-time budget accepts it.
- QBE is tiny and easy to emit; good intermediate target before a custom x86-64/AArch64 backend if the owner ever wants full independence. "C as intermediate output" is the lowest-effort path to C-class speed and is what C3/Go/Nim have demonstrated at various points.
- Caveat: C-as-IR makes precise stack maps hard (matters if a tracing GC is ever chosen) and makes tail calls/zero-cost exceptions awkward. Neither is on the v0.1–v0.4 path.

## 6. Prior art lessons (tight)

- **Rust:** proved ownership/borrow checking works; also the cautionary tale — compile times (monomorphization + borrow checking + LLVM) and borrow-checker friction are the two costs Vice is trying not to pay; keep borrow-like rules opt-in or compiler-inferred, not programmer-annotated [compile-time discussion](https://news.ycombinator.com/item?id=44618535).
- **Go:** fastest realistic "big language" compile loop and a tracing GC that is fine for most servers; but late generics and `(val, err)` rather than sum types made error handling verbose. Lesson: fast compiles + small language + GC get you far; borrow Go's tooling discipline (single `go` binary, `gofmt`), not its error model [Go 1.3 compiler](https://go.dev/s/go13compiler).
- **Zig:** hand-written parser and fast compiles; explicit allocator parameters are a clean answer to "automatic memory" for systems work but fail the "no manual management" goal; a huge C++ stage1 was later replaced by self-hosted Zig (bootstrap cost is real, plan for it) [Zig goodbye C++](https://ziglang.org/news/goodbye-cpp).
- **Swift:** ARC is automatic and fast in practice, but compiler type-inference/extension complexity badly hurts compile time; ARC needs no cycle collector only if weak refs are used correctly. Lesson: keep inference local; COW makes value types cheap.
- **Vale:** regions + generational references + single ownership is impressive, but implementation complexity has kept it experimental for years. Lesson: don't make unproven advanced memory analysis the v0.1 core [Vale linear aliasing](https://vale.dev/linear-aliasing-model).
- **Austral:** linear types give a tiny, easy-to-check compiler with excellent errors, and no GC/RC overhead; but explicit consume/free is too manual to be "automatic", and even its bootstrapper had no separate compilation. Steal the checker's diagnostic style, not the default model [Austral linear types](https://austral-lang.org/tutorial/linear-types), [Lessons from Writing a Compiler](https://borretti.me/article/lessons-writing-compiler).
- **Lobster:** compile-time RC ownership is the best demonstration that RC can be mostly compiled away without exposing lifetimes to the user; validate the ownership-inference tier [Lobster memory management](https://aardappel.github.io/lobster/memory_management.html).
- **Koka:** Perceus is the reference algorithm for precise RC + reuse; research language, effects system is orthogonal; don't inherit the whole thing [Perceus](https://dl.acm.org/doi/10.1145/3453483.3454032).
- **Roc:** immutable value semantics + RC without cycles is the cleanest existing answer; also a live experiment in rewriting a compiler from Rust to Zig because of compile speed — both a validation and a warning: compiler language/toolchain cost matters a lot [Roc–Zig rewrite thread](https://news.ycombinator.com/item?id=42935516), [Roc fast](https://roc-lang.org/fast).
- **Gleam/Hare/Odin/C3/Mojo/V:** Gleam = small compiler + single toolchain + good errors + no null/exceptions; Odin = data-oriented, manual/allocator-based; V = Perceus-style autofree promised, still maturing and has had correctness criticism; Mojo/C3 lean on MLIR/LLVM and inherit its compile-time cost; Jai = skipped (closed source, low public evidence).

## 7. AI-agent-oriented design

Things that measurably help a machine author (and don't hurt humans):
- **Explicit, published EBNF grammar** in the repo; parser follows it exactly. LLM tooling can even constrain generation against the grammar [SynCode](https://arxiv.org/pdf/2403.01632v3).
- **Regularity over terseness:** one way to declare things, one way to call things, no overloaded keywords, no operator-overload magic, fixed precedence table, mandatory braces (no indentation significance), one statement per line encouraged.
- **Canonical formatter** (`vice fmt`) whose output is idempotent and is the form the parser is tuned to; diffs stay stable across agents.
- **Stable error codes + JSON diagnostics**, with spans and "expected/found" and grammar context; deterministic ordering; nonzero exit codes. Agents fix errors by code.
- **Single toolchain binary** (`vice check|build|run|fmt|test`), one manifest (`vice.toml`), one module layout (`src/`), semantic version in the manifest. No multiple entry points, no hidden build scripts, no plugins.
- **No hidden magic:** no implicit conversions, no implicit globals, no macros/procedural codegen, no null, no exceptions, no garbage collection pauses (determinism), no hash-order-dependent behavior, explicit visibility and imports (no globs), exhaustive match required, warnings deterministic.
- **Strong static checks up front** (types, exhaustiveness, unused/unreachable) so the agent gets feedback without running; plus a `vice check` that is fast enough to run in a loop.
- **Built-in test runner** with snapshot-friendly output; agents can self-check without extra frameworks.
- **Small AST/diagnostic surface** so the owner can write agent prompts/grammar docs that stay current.

## 8. Self-hosting bootstrap plan

**What the bootstrap compiler needs in Vice:** lexer (strings, escapes, numbers, identifiers, comments), parser over the full grammar, ADTs/enums + match, structs, arrays/`Vec` + string slicing, integer/float/char/bool, `String` maps or sorted arrays, modules/imports, recursion, `Result`-style errors, file IO and argv, process exit, print. Not needed: closures, traits, concurrency, GC (arena allocation is enough and natural for a compiler), generics (can be added after stage1) — though generics make the compiler source far less repetitive; get them in before the rewrite if budget allows.

**Plan:**
1. Keep the Rust stage0 as the oracle and bootstrap. It defines semantics.
2. Write a `stage1/` compiler in Vice targeting the **same C backend** as stage0 (reuse the runtime C headers/functions, not the Rust code).
3. Bootstrap chain: stage0(Rust) builds stage1(Vice) → stage1 builds stage2(Vice) → verify stage2 binary/object hash equals stage1's output for the compiler's own source (the standard fixpoint check; see [rustc bootstrapping](https://rustc-dev-guide.rust-lang.org/building/bootstrapping/what-bootstrapping-does.html)). Do not proceed until stage1 compiles itself and stage1==stage2.
4. Features discovered during the rewrite go into stage0 first unless stage0 is frozen; the most common bootstrap failure is the loop pushing semantics changes into the language and never converging.

**Features to keep out of the bootstrap until after fixpoint:** traits, closures, cycle handling, macros, optimizer passes, incremental compilation, LSP. **Order to fastest self-hosting:** primitives/IO → functions/control flow → structs + enums + match → arrays/strings (`Vec`, `String`) → modules/imports → generics (needed for `Vec<T>`-style code) → traits/interfaces → closures (probably never in bootstrap) → nothing else.
Pitfalls: host/target integer mismatch (Rust `usize` vs Vice `u64`), relying on host maps/strings semantics, non-deterministic iteration order in the bootstrap compiler's output, forgetting that stage1's diagnostics must be good enough to debug stage1, and bootstrapping before the stdlib is usable.

## 9. Concrete v0.1 proposal

**v0.1 goal:** `vice run hello.vc` works end-to-end with real phase boundaries and JSON diagnostics. One coding session. No optimization, no codegen, no GC.

In scope:
- CLI: `vice run <file>`, `vice check <file>`, `vice --version`, `--json` diagnostics.
- Lexer: ints (`i64`), floats (`f64`) optional, strings with escapes, bools, `let`/`var`, identifiers, keywords, operators, `//` and `/* */` comments, newlines as separators.
- Parser: top-level `fn name(a: T, b: T) -> T { ... }`, `let`/`var`, assignment, `if/else`, `while`, `return`, expression statements, function calls, parenthesized expressions, unary/binary ops with Pratt precedence, block expressions? (no — statements only). Parse recovery to `;`/`}`.
- Types: `i64`, `bool`, `String`, `()`. `let` infers from initializer; function params/returns explicit.
- Typecheck: name resolution (locals, functions), arity/type checks, no implicit conversions, `print` builtin, error collection with codes/spans.
- Runtime: tree-walking interpreter, values in an arena, `print` to stdout, exit code 0/1.
- Tests: a `tests/` folder of `.vc` files + expected output; `cargo test` golden tests; a `vice check --json` snapshot test.
- Docs: `docs/language/grammar.ebnf`, `docs/language/errors.md`, a 1-page `README`.

Out of scope (explicitly): structs, enums/match, arrays/strings beyond `String` literals + print, closures, generics, traits, modules/imports, packages, null, exceptions, GC/RC, optimizer, native codegen, formatter, LSP, self-hosting, macros, concurrency. (Enums/match are v0.2's first task.)

**Roadmap:**
- **v0.1 (this session):** interpreter loop above, typed AST, JSON diagnostics, golden tests.
- **v0.2 (next):** structs, enums/ADTs, exhaustive match, `Result`/`Option`, `?`, arrays/`Vec`, mutable state rules, modules/imports; value-semantics spec; error recovery in typechecker.
- **v0.3:** bytecode VM or direct C99 backend (recommend C99 directly), runtime in C, arena → RC (explicit `dup`/`drop` in IR), `vice fmt`, stdlib v0.
- **v0.4:** bidirectional inference + monomorphized generics + traits/interfaces + closures; package manifest; compile-speed budget test.
- **v0.5:** stage1 compiler in Vice for the bootstrap subset; stage0→stage1→stage2 fixpoint check; start deleting stage0-only features.
- **v0.6+:** Perceus reuse + multiplicity analysis, Lobster-style ownership elision; Cranelift/QBE backend; benchmarks vs C/Rust; optional tracing-GC escape hatch if ever needed.

## Contradictions in the stated goals
1. **"Automatic memory management" vs "C/Rust speed" vs "memory safety."** Rust-style speed+safety comes from *manual, compiler-checked* ownership, which is not automatic. Tracing GC is automatic+safe but gives up tail latency/peak memory and C-class consistency. Resolution: value semantics + automatic RC/reuse (Koka/Roc, proven near-GC speed and no cycles) as the default; reserve ownership/uniqueness as an *optimization and opt-in* not a semantic requirement; accept a small constant penalty on allocation-heavy code, recover it with reuse/uniqueness in v0.5+. Document that "C/Rust speed" means "within a small factor of optimized C on non-GC-bound code with explicit `unique` on hot paths", not "identical".
2. **"Fast compilation" vs generics + monomorphization + optimization backend.** Resolution: keep the frontend single-pass-ish and local; no LLVM in the default pipeline (C backend + `cc` in dev; Cranelift/QBE later); monomorphize with caching; measure compile time in CI from v0.3.
3. **"AI agents are the audience, humans matter less" vs "not completely unreadable."** Resolution: regularity, explicit grammar, and canonical formatting serve both; do not chase ergonomics (implicit conversions, sugar, terseness). Explicit > short everywhere.

## Sources
- Kept: [Perceus: Garbage Free Reference Counting with Reuse (PLDI'21)](https://dl.acm.org/doi/10.1145/3453483.3454032) — core RC+reuse algorithm; [Roc on cyclic data](https://langdev.stackexchange.com/a/195) and [Roc fast](https://roc-lang.org/fast) — immutable value semantics removes cycles; [Lobster memory management](https://aardappel.github.io/lobster/memory_management.html) — ownership-inferred RC; [Austral linear types](https://austral-lang.org/tutorial/linear-types) and [Lessons from Writing a Compiler](https://borretti.me/article/lessons-writing-compiler); [Vale linear-aliasing model](https://vale.dev/linear-aliasing-model); [Zig goodbye C++](https://ziglang.org/news/goodbye-cpp); [Go 1.3 compiler overhaul](https://go.dev/s/go13compiler); [rustc bootstrapping](https://rustc-dev-guide.rust-lang.org/building/bootstrapping/what-bootstrapping-does.html); [rustc JSON diagnostics](https://rust-lang.github.io/rustc-guide/diag.html); [Bour & Pottier LRgrep](https://cambium.inria.fr/~fpottier/publis/bour-pottier-lrgrep-2026.pdf) and [hand-written parser survey](https://news.ycombinator.com/item?id=28258945); [Cranelift](https://cranelift.dev); [QBE](https://c9x.me/compile/); [Roc–Zig rewrite discussion](https://news.ycombinator.com/item?id=42935516); [Gleam FAQ](https://gleam.run/frequently-asked-questions).
- Rejected/deprioritized: Reddit/HN opinion threads used only as sentiment, not evidence; low-quality SEO summaries of language comparisons; "agentic programming language" marketing pages with no implementation.

## Missing evidence / limitations
- No `document`/fetch or `source_check` tool was available in this run; claims rest on search-result snippets from primary sources (papers, official docs, project pages) rather than full-page verification. Quantitative figures (RC vs GC overhead, Cranelift vs LLVM percentages) should be re-checked against the linked PDFs before being quoted as hard numbers.
- No repository inspection was performed (task states the repo is empty).
- Exact Perceus runtime overhead on mutable/imperative workloads is workload-dependent and not established by any cited source; treat "small constant factor" as an expectation to benchmark in v0.6, not a measured fact.
