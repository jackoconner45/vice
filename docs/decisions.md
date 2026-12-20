# Vice — Decisions for v0.2–v0.6 Open Questions

Resolves the seven open questions in `vice.md` §7. Owner guidance for this pass: **functional first, not the absolute best** — pick the smallest decision that keeps Perceus-style RC (v0.3), the C99 backend (v0.3), self-hosting (v0.5), and fast compilation reachable. Surface syntax and module layout are pinned in [syntax.md](syntax.md) / [grammar.ebnf](grammar.ebnf); where an older snippet below differs, those documents win.

Date: 2026-12-19 (updated 2026-12-20 for self-hosted stage1). Status: implemented for v0.2–v0.6, including v0.5 self-hosting in `stage1/`. Stage1 is the development line; frozen Rust stage0 (`src/`, tag `stage0-freeze`) is kept only as the offline bootstrap and semantic oracle. Anything marked **Assumption** records the default used by the implementation.

---

## 1. Ownership lowering in the IR (v0.3 prerequisite)

> **Superseded backend target (2026-12-19):** C99 source generation is replaced by a direct native x86-64 backend (see §9). The typed-IR, ownership-pass, and RC-runtime design below still applies; wherever this section says C99/C codegen, read native x86-64 codegen. C-specific runtime notes (`ViceObj*`, plain-C runtime, `cc -O0`) remain historical. §9 records the implemented liveness-based last-use RC lowering, verifier, and v0.6 optimizations (borrowed builtin arguments/ownership elision, uniqueness fast-path COW, specialized per-type drop/clone/eq helpers, tagless enums/static unit singletons, compact headers, and small-object pool reuse); static Perceus reuse specialization remains the measured >2.0x revisit item.

**Decision:** Lower the typed AST to a **typed three-address CFG over basic blocks and named virtual locals/slots (no SSA, no phi nodes)**, with exactly two ownership instructions — `dup %x` and `drop %x` — inserted by a liveness-based pass running after type checking and before native x86-64 codegen. v0.3 implemented Perceus-style last-use ownership transfer; v0.6 added ownership elision for borrowed builtin arguments, uniqueness-based in-place COW, and specialized drops. Static Perceus reuse/reuse specialization remains deferred pending the >2.0x trigger.

### IR shape

- Basic blocks with an instruction list and one terminator: `br label`, `condbr %c, L1, L2`, `ret %v`, `abort`.
- Temporaries are single-assignment. Values live across block boundaries (parameters, source `var` locals, and merge results) use named slots; this avoids phi nodes and ownership-on-phi rules, and maps directly to C locals.
- Every value has a concrete type in the IR. Types partition into:
  - **Trivial** (copied by value, no ownership ops): `i64`, `f64`, `bool`, `()`, and structs/enums containing only trivial fields.
  - **Owned** (one heap reference): `String`, `Vec<T>`, and any struct/enum containing an owned field. In v0.3 owned values are uniformly represented as `ViceObj*` (one pointer); unboxed small aggregates are deferred.

### Ownership operations and instruction signatures

| IR instruction | Ownership effect |
|---|---|
| `%r = dup %x` | Borrows `%x`; returns a new owned reference to the same object (`rc += 1`). |
| `drop %x` | Consumes `%x`; one reference released (`rc -= 1`, frees at 0). |
| `%r = call f(%a, ...)` | Consumes every owned argument; returns one owned reference if the result type is owned. |
| `%r = alloc ...` / constructor | Consumes owned field operands; returns owned value with `rc = 1`. |
| Scalar ops, comparisons, tag tests, field/tag reads | Borrow operands; return scalar or borrowed view. |
| `getfield` returning an owned field | Borrows the parent; lowering emits `dup` when the field is bound to an owned slot. |

- **Calling convention:** owned parameters are **consumed** by the callee (caller transfers ownership; callee drops or returns them). Owned return values transfer to the caller. Trivial values follow normal by-value C conventions.
- **Pattern matching / `?` / `&&` / `||`:** all desugared into CFG control flow *before* the ownership pass. `?` becomes a tag test plus early `ret`/branch; no separate unwind path or cleanup stack exists. Match on an owned scrutinee borrows the tag, `dup`s any owned field bound into the branch, and lets the scrutinee be dropped at its own last use in the enclosing path.
- **Mutation of `String`/`Vec`:** no `&mut`/borrow IR ops in v0.3. A mutating stdlib operation has the consuming signature `fn op(owned T, ...) -> owned T` (e.g. `push(v, x)` consumes `v`, returns the updated `Vec`). Ownership lowering turns `push(v, x)` on `var v` into a consuming call whose result replaces the slot. The runtime uses `vice_is_unique` internally to mutate in place when `rc == 1`, else copies (see §4).
- There is no `move` op: a **borrow use** reads a value, a **consume use** (call/alloc arg, return) transfers it.

### Pass order

```
lex -> parse -> typecheck -> IR lowering -> ownership pass -> IR verifier -> native x86-64 codegen -> as/cc
```

At v0.4, monomorphization happens during/after typechecking and before the ownership pass, so the pass sees only concrete owned/trivial types.

### Minimal v0.3 Perceus algorithm

This is the core of Perceus §2.2 (precise, ownership-transferring RC with last-use drop placement); the optimization passes in §2.3–2.5 of the paper are deferred ([Perceus, PLDI'21 / MSR-TR-2020-42 v4](https://microsoft.com/en-us/research/wp-content/uploads/2020/11/perceus-tr-v4.pdf)).

1. **Liveness:** backward dataflow fixpoint over the CFG computing live-in/live-out sets for owned slots only. Loops converge by standard iteration; cost is linear in instructions times live owned slots.
2. **Use classification:** for each instruction and each owned operand:
   - **Consume use**, operand still live after the instruction: emit `dup %x` before the instruction and pass the duplicand; the original slot keeps its reference.
   - **Consume use**, operand not live after: last use; ownership transfers, emit no `dup` and no `drop`.
   - **Borrow use**, operand live before but not live after: emit `drop %x` after the instruction.
   - **Definition of an owned slot:** the new value owns one reference; if the result is not live after its definition, drop it immediately.
   - **Assignment to an existing owned `var` slot:** if the RHS consumed the old slot value (e.g. `v = push(v, x)`), that value is moved and nothing extra is dropped; otherwise drop the old value after evaluating the RHS and before storing the new one.
   - **Control-flow edges:** on any edge where an owned slot is live at the predecessor's end but not live-in at the successor (e.g. an `else` path that never uses the value, loop exit, or a `return` leaving unused locals), insert `drop` on that edge. Function entry parameters unused on a path get the same treatment.
3. **Verifier (assert-based):** every owned definition is consumed or dropped exactly once on every path; no borrow use of a dropped slot; no double drop; at every `ret`, all live owned slots except the returned handle have been consumed or dropped. Run it in tests/debug builds; it is cheap and catches pass bugs before C.

### Worked micro-example

Assume stdlib functions `concat(String, String) -> String`, `len(String) -> i64`, and `print(String) -> ()` all follow the consuming convention (`print` drops its argument).

```vice
fn ex(a: String, b: String) -> String {
    let s = concat(a, b);
    if (len(s) > 3) {
        print(s);
    } else {
        print(a);
    }
    return s;
}
```

Owner-annotated IR (inserted ops marked `// insert`):

```
entry:
  %a1 = dup %a                // insert: %a is used later in else
  %s  = call concat(%a1, %b)  // consumes %a1 and %b (last uses)
  %s1 = dup %s                // insert: %s is needed after len
  %n  = call len(%s1)         // consumes %s1; len drops it internally
  %c  = gt %n, 3
  condbr %c, then, else

then:
  drop %a                     // insert: %a dies on this path unused
  %s2 = dup %s                // insert: print consumes, return still needs %s
  %u  = call print(%s2)       // consumes %s2
  br join

else:
  %u2 = call print(%a)        // consumes %a (last use on this path)
  br join

join:
  ret %s                      // last use: ownership transferred to caller
```

On both paths `%s` ends with exactly one reference: transferred at `join`; `%a` has one reference (dropped in `then`, consumed by `print` in `else`); `%b` and `%a1` are consumed by `concat`. Branch duplication falls out of liveness: no explicit "branch dup" rule is needed because a value live on both paths is one reference, and only a *consuming* use with a later use forces `dup`.

### C runtime invariant

```c
typedef struct { uint64_t rc; uint32_t type_id; uint32_t flags; } ViceHeader;
// Owned values point to a heap object whose payload follows the header.
```

- New objects start at `rc = 1`; string literals are fresh heap-owned `String`s in v0.3 (uniform ownership; immortal static literals deferred).
- `vice_dup(p)` increments `rc` and returns `p`; `vice_drop(p)` decrements `rc`; at 0 it invokes the generated type's drop function (drops owned fields in declaration order) and calls `free`. `vice_is_unique(p)` is `p->rc == 1`, used only by COW stdlib mutators, not emitted by the ownership pass.
- Generated code obeys: every live owned slot/field holds one unit of ownership; owned pointers are never copied by plain assignment except through `vice_dup`; every owned value is consumed or dropped once on every path; an object's `rc` is never 0 while reachable; trivial values never touch the runtime.
- Safe language values cannot create reference cycles, so recursive drop terminates (see Risks for deep-recursion stack use).
- Runtime allocation uses libc `malloc`/`realloc`/`free` plus the v0.6 small-object pool (`vice_obj_new`/`vice_obj_free`); there is no interpreter arena.

**Deferred:** static Perceus reuse analysis (`drop_reuse` tokens, `Cons@ru`) and reuse specialization (not needed for the measured v0.6 gate; revisit on >2.0x or >25% RC profile), opt-in `unique`/`iso` surface syntax (automatic uniqueness-based COW mutation is implemented), static immortal literals, unboxed small aggregates, `unsafe`/`MutRef`/FFI, tracing GC. Implemented in v0.6: borrowed builtin arguments/ownership elision, specialized per-type drop/clone/eq helpers, compact 16-byte headers, tagless two-variant enums/static unit singletons, and small-object pool reuse.

**Risks:** (a) liveness + edge-drop insertion must handle loops, early returns, and `?` correctly; the IR verifier is the safeguard. (b) Consuming convention emits extra `dup`/`drop` around calls whose arguments are still used afterwards; that is intentional and is fixed by borrow inference in v0.6. (c) Recursive C `drop` can overflow the stack on very deep values (e.g. a 1M-node linked list); v0.3 benchmarks use depth-20 trees/bounded lists; an iterative drop worklist is a v0.6 optimization if it shows up. (d) Ownership pass bugs are use-after-free/leak bugs: keep the verifier on in tests.

---

## 2. RC overhead measurement (v0.6 gate)

**Decision:** Measure four small workloads against hand-written equivalent C compiled with the same `cc -O2`, using wall-clock time and peak RSS via `hyperfine` (or `/usr/bin/time`), and gate further memory-management investment at **≤ 2.0× C** on every workload; 2–3× triggers the v0.6 optimization tier, > 3× after optimizations triggers an owner decision on a tracing-GC design spike (not implementation).

### Workloads (2–4, checked in under `bench/`)

| Workload | Shape | Stresses |
|---|---|---|
| `list_sum` | Cons a `List<i64>`/immutable ADT list of 1,000,000 elements, then sum it. | Allocation-heavy immutable data; Perceus reuse target. |
| `string_build` | Build 200,000 small strings, join them (`join(v, sep)`), compare result. | String allocation, concatenation, RC traffic. |
| `tree_fold` | Build a balanced binary tree of depth 20 (1,048,575 nodes) of `i64`, then fold-sum. | Recursive ADT allocation/traversal; reuse/specialization target. |
| `mut_loop` | `var v: Vec<i64> = Vec::with_capacity(65536);`; 1,000,000 pushes + 1,000,000 sets in a loop; also a `Map<String, i64>` counter loop (200,000 updates). | Imperative mutation; confirms unique/COW in-place path is near C. |

Each program prints a checksum of its result and the C baseline uses the same checksum so `cc -O2` cannot dead-code-eliminate work. The initial target was ~0.2–1 s per run; the checked-in workloads run in ~0.03–0.10 s per run on the recorded machine, so 15-run medians keep noise low.

### Baselines

- **Primary (gating): equivalent C.** Hand-written `bench/c/<name>.c`, same algorithm, same `cc -O2` flags as Vice's release builds, libc `malloc`/`free`/`realloc`. This is reproducible with one toolchain and controls for machine/compiler changes.
- **Informational (not gating):** the same workload in Go if the Go toolchain is present (a tracing-GC reference point), and published Koka/Roc numbers only as context. Do not gate on Koka/Roc/Go numbers: they vary by toolchain version, allocator, and machine.
- Compare against C only on the same machine, in the same job/run, at the same time. Optionally include a second `C + arena` variant as a non-gating upper bound, not a comparison target.

### Methodology

- Run `hyperfine --warmup 5 --runs 20 --export-json results.json` with both commands in one invocation; use `--metrics time_wall_clock,memory_peak_resident` (supported by hyperfine v2; `memory_peak_resident` is Linux/macOS RSS) ([hyperfine](https://github.com/sharkdp/hyperfine)). The checked-in `bench/gate.py` implements the fallback instead: Python `perf_counter` wall medians over 15 runs and `/usr/bin/time` peak RSS medians over 5 runs.
- Record medians (and min/max) per command; compute ratio `median_vice / median_c` per metric per workload. Pin the compiler/runtime flags (`cc -O2`, same runtime libc allocator) and record `cc --version`, CPU model, and `nproc` in the JSON/markdown artifact.
- Run on a quiet machine (no concurrent build/test jobs). For the v0.6 gate, repeat the whole measurement on a second day and use the worse median; do not decide from a single noisy run.
- From v0.3 onward, run the suite as a **non-gating** smoke check so regressions are visible early; the hard gate is applied at v0.6.
- Validate correctness of every workload first (checksum equality); a benchmark that skips work is a bug.

### Decision thresholds (defaults used by the implementation; adjust only with measured evidence and owner approval)

| Observation (per workload, median) | Action |
|---|---|
| Wall time ≤ 2.0× C and peak RSS ≤ 2.0× C on all four | Pass. No new memory-management work; publish numbers in `bench/RESULTS.md`. |
| Any workload 2.0–3.0× wall time or RSS; none > 3.0× | Enter v0.6 optimization tier, in this order: (1) inferred borrows/ownership elision for non-escaping params and locals; (2) Perceus reuse analysis + reuse specialization for ADT patterns; (3) verify uniqueness-based in-place mutation is actually taken on `mut_loop` (a regression here is an implementation bug, not a GC argument). Re-measure; target ≤ 2.0×. |
| Any workload > 3.0× C after (1)–(3), or allocation-bound workloads remain > 2.0× and profiling shows RC dup/drop/free > 25% of samples | Write an owner-reviewed design spike comparing (a) further ownership/multiplicity analysis vs (b) tracing-GC fallback (with C-backend stack-map cost noted). Do not start a GC implementation without explicit owner approval. |
| Peak RSS > 2.0× C | Treat as a retention/last-use placement bug or COW-copy regression first; investigate before drawing GC conclusions. |

The 2× target matches Koka's stated Perceus goal ("within 2x of C/C++") and is the owner's "C/Rust class within a small factor" resolution ([Koka book, Perceus section](https://koka-lang.github.io/koka/doc/book.html)).

**Status (v0.6 implemented):** `bench/gate.py` measures all four workloads against the freed C baselines (fallback method: `perf_counter` wall medians, `/usr/bin/time` peak RSS medians). Latest recorded medians (`bench/RESULTS.md`, `bench/results.json`): `list_sum` 0.66x wall / 1.00x RSS, `string_build` 0.91x / 1.00x, `tree_fold` 1.20x / 1.24x, `mut_loop` 1.43x / 0.99x — all <=2.0x, so the gate passes. Implemented tier-1 ownership elision (borrowed builtin arguments), uniqueness fast-path COW mutation, compact 16-byte headers, tagless two-variant enums with static unit singletons, specialized per-type drop/clone/eq helpers, and a small-object pool/reuse allocator. Static Perceus reuse/reuse specialization was not needed for this gate; the documented >2.0x trigger remains the revisit condition.

**Deferred:** running the gate automatically per-PR (benchmarks are noisy; CI does not run `bench/gate.py`, and `bench/run.sh` remains a non-gating smoke check), Koka/Roc/Go automated comparisons, microbenchmarks of individual RC ops, further allocator tuning, and any GC work.

**Risks:** `cc -O2` can optimize away identical C work unless the checksum is printed; peak RSS on shared runners can include harness overhead (use workloads with multi-MB heaps and measure the child); workload selection biases results (four distinct shapes mitigate this; owner may add one real compiler-like workload after stage1 exists).

---

## 3. Generics compile-time cost (v0.4)

**Decision:** Monomorphize generics at concrete call sites with an in-memory, whole-program worklist cache keyed by `(generic name, canonical concrete type arguments)`, instantiate only from reachable roots (`main`, plus `test_*` under `vice test`), and fail loudly at **4,096 total instantiations** or **256 instantiations of one generic definition** per compilation; no dictionary passing and no persistent cache in v0.4.

### Policy

- **Whole-program compilation:** v0.4 compiles one project (one `vice.toml`, all `src/` modules) in one compiler invocation. There is no separate compilation and no cross-crate cache, so "cache" means an in-memory map for the duration of one `vice build`/`vice check`.
- **Worklist:** start from reachable roots (`main` normally, `test_*` under `vice test`); when a reachable call/type reference needs `f[ConcreteTypes]`, canonicalize the type arguments, look up `(generic name, args)` in the cache, and enqueue a monomorphized copy only on a miss. Unreachable concrete functions, impl methods, generic definitions, and invalid instantiations inside them are neither checked nor emitted. Recursive generic calls with the same concrete types hit the cache; polymorphic recursion that keeps producing new types is terminated by the limit and reported as an error.
- **Cache key:** `(generic name, canonical type args)` where canonicalization resolves all inference variables and encodes nested `Ty` values structurally in parameter order (`ty_key`). Key equality is structural; the emitted symbol name is deterministic from the generic name plus a hash of the canonical type encoding (collision-checked against used names). Deterministic names also permit linker deduplication if separate compilation is ever added — the same dedup-by-name idea as Go's GC-shape stenciling ([Go generics implementation — GC shape stenciling](https://go.dev/design/generics-implementation-gcshape)).
- **Cache contents:** the monomorphized typed body and its emitted function symbol; the ownership pass runs once per instantiation after types are concrete. Generic types (`Vec<T>`, user `struct Box<T>`) get one layout/drop function per concrete type tuple, keyed the same way.
- **Limits (constants, no CLI flag initially):**
  - 4,096 total monomorphized functions/types per compilation.
  - 256 instantiations of any single generic definition.
  - On exceeding either limit: hard error with a stable code (new `E08xx` code at implementation), naming the generic, the type arguments, and the count. No partial codegen, no silent fallback.
  - Raise a limit only after a measured compile-budget reason and an update to this file; a real compiler-sized program at v0.5 is expected to stay far below both limits.
- **Why no dictionary passing fallback:** v0.4 has no trait objects/runtime type information, and adding an `Any`-like erased representation would complicate the RC backend and native layouts for a case that does not occur in the bootstrap path. If a real program hits the limit after v0.5, the owner can revisit a hybrid (e.g. Go-style shape stenciling + dictionaries) with measurements; that design doc already notes instantiation count can grow exponentially with type parameters.

**Status (v0.4 implemented):** worklist/cache and 4,096/256 limits (`E0801`/`E0802`) are implemented in `src/checker.rs`; trait bounds and static trait dispatch are integrated with monomorphization. Reachability is enforced from roots (`main` normally, `test_*` under `vice test`): concrete functions and impl methods are stored raw and resolved/checked/lowered/emitted only when reached from a root. Generic templates are not checked or lowered unless instantiated; dead concrete functions and the instantiations they would make produce no diagnostics or code. Explicit turbofish call syntax is not added (bidirectional expected types/arguments drive inference).

**Deferred:** cross-crate/persistent instantiation cache, incremental compilation, GC-shape stenciling or dictionary passing, function/argument specialization beyond monomorphization (including Perceus reuse specialization), const generics, type-level integers, higher-kinded types, associated-type-heavy traits, trait objects/dynamic dispatch. Unreachable functions, impl methods, and generic instantiations produce no code.

**Risks:** the 4,096/256 numbers are assumptions until measured on stage1-sized code at v0.4–v0.5; monomorphization multiplies generated code size, so the compile-time budget (§5) and the `as`/`cc` assemble-and-link stage are the real constraint; polymorphic recursion is rejected only by hitting the cap, with a somewhat blunt diagnostic.

---

## 4. String and collection semantics (pinned in v0.2)

**Decision:** `String` and `Vec<T>` have **immutable value semantics with structural (content) equality**; runtime objects are reference-counted and copy-on-write, mutating in place only when uniquely referenced (`rc == 1`). No move semantics, no borrow checker, no observable aliasing, no references, no cycles.

This is option (a) "immutable COW values" at the language level, with option (b) uniqueness-based in-place mutation as the *invisible* implementation strategy — the model Roc uses: values are semantically immutable and opportunistic mutation happens only when nothing else refers to them ([Roc functional](https://roc-lang.org/functional), [Roc lists — "Updating in Place"](https://roc-lang.org/docs/stable/langref/lists)). Option (c) (move semantics checked by the typechecker) is rejected: it contradicts "no borrow checker" and adds ownership friction/compile cost for no v0.2–v0.5 benefit.

### Concrete v0.2 checker and spec rules

- **Copying:** for every type `T` (including `String`, `Vec<T>`, structs, enums), `let b = a;` and passing `a` to a function are always allowed and never invalidate `a`. Semantically this copies the value; at runtime owned values share an RC handle (O(1) dup) and diverge on the first write. There are no move errors and no lifetime/ownership rules visible to the checker. (No references exist in v0.2; `Vec` elements and function args are values, never `&T`.)
- **Immutability:** `let` bindings cannot be reassigned or mutated. `var` bindings can be reassigned and can call mutating operations; a mutating method call or indexed assignment requires a **mutable receiver binding** (`var v`). Passing a `Vec` to a function does not give the function permission to mutate the caller's value: the callee receives a value copy, and any mutation inside it is invisible to the caller (unless the callee returns the new value).
- **`String`:**
  - UTF-8, immutable; there are no mutating operations.
  - `let t = s;` leaves both valid; `s + t -> String` returns a new string and leaves both operands valid.
  - `==`/`!=` compare bytes (content equality, never pointer identity); `< <= > >=` are lexicographic byte order. `a == b` is true for `let b = a;` and remains true until one binding is replaced.
  - `len(s) -> i64` is byte length; `byte_at(s, i) -> i64` returns 0..=255; `slice(s, start, end) -> String` takes byte offsets and is checked (bounds and UTF-8 code-point boundaries; violation aborts with a stable runtime error code, v0.2 assigns `E07xx`).
  - String literals are immutable values; no interior mutable sharing.
- **`Vec<T>`:**
  - `Vec::new()` creates an empty vector (expected-type annotation supplies `T`, e.g. `let v: Vec<i64> = Vec::new();`); `Vec::with_capacity(n)` is the preallocating form; `len(v) -> i64`; `is_empty(v) -> bool`.
  - Indexing `v[i]` (read) returns `T` by value (a copy semantically; RC `dup` at runtime if owned). `i` is `i64`; valid range is `0 <= i < len(v)`; out-of-range (including negative) is a checked runtime abort with a stable `E07xx` code, never UB. `get(v, i) -> Option<T>` is the non-aborting form (out-of-range returns `None`).
  - Mutation: `push(v, x)`, `pop(v) -> Option<T>`, `set(v, i, x)` / `v[i] = x` require `var v`; bounds-checked as above. `set` replaces the element; `x` remains valid after the call. `pop` on empty returns `None`.
  - `v == w` for `Vec<T>` is element-wise equality (requires `T` to support `==`; compiler rejects equality on unsupported element types in v0.2). No pointer-identity equality in safe code.
  - Aliasing rule by example: `var a: Vec<i64> = Vec::new(); push(a, 1); let b = a; push(a, 2);` must leave `b == [1]` and `a == [1, 2]`; whether the runtime shares the buffer before `push(a, 2)` is unobservable. `let b = a` shares; the first mutation with `rc > 1` copies; with `rc == 1` the runtime mutates in place.
- **Arrays and other aggregates:** fixed arrays `[T; N]`, structs, and enums follow the same value rules (copy on assignment/passing, `var` required for mutation). Equality is structural where the compiler supports it; `match` destructures values.
- **No cycles:** there are no references/handles in safe code. Recursive ADTs and nested `Vec`/`String` form finite trees (values cannot contain themselves), so RC never sees a cycle and needs no cycle collector. Out-of-scope escape hatch for cyclic data: arena + integer indices, then `unsafe`/`MutRef` later.
- **Checker work in v0.2:** (1) mutating calls/assignments require `var` receiver; (2) bounds/UTF-8 checks are emitted by the compiler/runtime, not statically proven; (3) typecheck equality operands and `Vec<T>` element `==` support; (4) forbid `String` mutation syntax entirely; (5) no ownership/move/lifetime checking. The ownership pass in §1 is codegen machinery and is invisible to the checker.

**Status (implemented):** `String`/`Vec`/`Map`/arrays/structs/enums use immutable value semantics with structural equality, RC-backed COW and uniqueness-based in-place mutation (`vice_is_unique`/`vice_cow` with a unique fast path), checked indexing, and the documented `a`/`b` aliasing semantics. `Map` keys stay `String`/`i64`.

**Deferred:** references/borrowing in the surface language, slicing without copy, opt-in `unique`/`MutRef`/unsafe surface syntax, generic `Ord`/`Hash` trait-based collection methods, iterator/closure-based collection APIs, structural sharing/small-string optimization, and interior mutability. `String` Unicode `chars()`/grapheme handling is deferred; bootstrap operates on bytes and checked slices.

**Risks:** semantic COW can surprise users who expect in-place mutation through a shared value; the spec must state the "mutation only affects the variable" rule explicitly, with the `a`/`b` example above as the normative test. Deep structural equality on large `Vec`/strings is O(n) and can be accidentally quadratic in user code; acceptable in v0.2, document it. `Vec<T>` indexing copies `T`, which is costly for large aggregates until references/borrow optimizations exist; acceptable for bootstrap.

---

## 5. Compile-time budget (from v0.3, enforced in CI)

**Decision:** Adopt the numeric ceilings below, measured as medians on a pinned Linux runner with a script checked into the repo (`scripts/compile_budget.sh`), with CI failing any PR whose median exceeds a ceiling; regressions must be fixed in the same PR or require an owner-approved update to this table.

### Baseline (measured 2026-12-19, v0.1 repo)

4-core Linux x86_64, rustc 1.98.1, gcc 15.2.0, no dependencies, 1,338 LOC of Rust, warm filesystem cache:

| Measurement | Observed |
|---|---|
| Clean `cargo build` (debug) | 0.93 s |
| Clean `cargo build --release` | 1.07 s |
| Incremental `cargo build` (touch `src/main.rs`) | 0.12 s |
| `cargo test` (11 integration tests) | 0.38 s (test execution 0.00 s) |
| `cc -O0 hello.c` / `cc -O2 hello.c` | 0.04–0.12 s / 0.05–0.06 s |
| Release `vice run hello.vc` | < 0.01 s (not `check`/`build`: v0.1 CLI only has `run`) |

### Targets

Numbers are medians, not best-of-N; `vice build` emits native x86-64 assembly assembled with `as` and linked via `cc` (linker driver only) unless noted; "compiler-sized source" means the checked-in ~5,000-LOC Vice corpus at v0.3 and `stage1/` (10,000–20,000 LOC) at v0.5.

| Metric (bootstrapped stage1) | Active ceiling |
|---|---|
| stage1 `check` on its own source (`stage1/src/main.vc`) | ≤ 500 ms |
| stage1 `build` on its own source (`stage1/src/main.vc`) | ≤ 5 s |
| `vice check hello.vc` | ≤ 25 ms |
| `vice build hello.vc` (native asm + `as`/`cc` link) | ≤ 150 ms |
| `vice check` on 5k-LOC corpus (`corpus/main.vc`) | ≤ 250 ms |
| `vice build` on 5k-LOC corpus (native asm + `as`/`cc` link) | ≤ 1.0 s |
| `vice test` on repo golden suite (`tests/golden/test_suite.vc`) | ≤ 2.0 s |

The historical v0.3/v0.5 stage0 Rust build and `cargo test` ceilings are retired from the active gate; frozen stage0 is built only as the offline bootstrap prerequisite.

Notes: `vice check` shipped in v0.1, so its ceiling applies from v0.1 onward; the budget gate is CI-gated from v0.2 (see `vice.md` §5). `vice build` always emits native x86-64 assembly and links via `cc`; there is no external C compiler optimization stage. These numbers are deliberately generous ceilings (targets, not goals) with headroom for CI noise; tighten them at v0.4/v0.5 if the actuals are consistently far below.

### Methodology

- `scripts/compile_budget.sh`:
  - Bootstrap prerequisite: build frozen stage0 with `cargo build --release --offline` (or use `STAGE0`), then use it to build stage1; stage0 build/test timings are not gated.
  - CLI timings: warm runs timed with shell millisecond timestamps (`date +%s%N`), median of 5, for stage1 self-check/self-build (`stage1/src/main.vc`), `vice run hello.vc`, `vice check hello.vc`, `vice build hello.vc` (into a temp output dir), the 5k-LOC corpus `check`/`build`, and `vice test tests/golden/test_suite.vc`; no hyperfine dependency.
  - Print the table (values, ceilings, ok/FAIL, plus OS, cores, `rustc`/`cc` versions) to stdout; `--check` exits 1 on any ceiling failure. No `budget.json` or job-summary artifact is written.
- **CI:** `.github/workflows/ci.yml` builds frozen stage0 only to bootstrap stage1, then runs stage1 source formatting, `bash scripts/bootstrap_gate.sh` (which runs conformance and differential parity against stage1), and `scripts/compile_budget.sh --check` on a pinned `ubuntu-24.04` runner with a workflow concurrency group. Fail if any median exceeds its ceiling (80% warnings are not implemented). `cargo test` is historical frozen-stage0 coverage and is not part of the active CI gate.
- **Flakiness control:** medians of ≥5 runs; never gate on mean or single-run max; warm runs only for CLI commands (to remove first-run page-cache effects) and cold target dirs for clean builds; all timing ceilings include generous headroom; if the runner image/hardware changes, re-baseline and update this table in the same PR rather than loosening silently.
- **On regression:** the PR must either fix the regression or include an owner-approved change to this table with measured justification and updated expected numbers. No bypass labels. Review the table at every milestone (v0.3, v0.4, v0.5) and tighten ceilings if actuals are comfortably below them.

**Deferred:** per-function compile-time attribution, incremental compilation, caching of monomorphizations across invocations, measuring on macOS/Windows (target Linux CI), and `--release` (`-O2`) ceilings. Stage1 budget enforcement is active.

**Status (v0.6, stage1 primary):** `scripts/compile_budget.sh` bootstraps stage1 and enforces the active ceilings above: stage1 self-check <=500 ms / self-build <=5 s, `vice check hello.vc` <=25 ms, `vice build hello.vc` <=150 ms, 5k-LOC corpus check <=250 ms / build <=1.0 s, `vice test` golden suite <=2.0 s. All pass on the pinned environment; ceilings retain headroom for CI variance. Frozen stage0 is built only as the offline bootstrap prerequisite.

**Risks:** shared CI runners are noisy, so a hard gate can occasionally fail a PR for a borderline measurement; the median + headroom + pinned image mitigate this. The 5,000-LOC corpus must be representative; a pathological corpus can hide or exaggerate frontend costs. No budget covers toolchain upgrades that slow `as` or the `cc` linker driver; the `vice build` ceilings include assembling and linking, so a binutils/linker change can shift them and trigger a re-baseline.

---

## 6. Standard library scope

**Decision:** Ship only the modules the stage1 compiler needs: core types, `String`/`Vec`/`Map`, file IO, args/env/exit, process invocation for `cc`, formatting primitives, and built-in assertions/test discovery. Everything not needed for bootstrap stays out until after v0.5; package/ecosystem policy is explicitly deferred until after self-hosting.

### Minimal v0.2–v0.5 stdlib surface

| Area | Required surface (minimum) |
|---|---|
| Core | `Option<T>` (`Option::Some`, `Option::None`), `Result<T, E>` (`Result::Ok`, `Result::Err`), `?` (language feature), `()`; `bool`, `i64`, `f64` operations already in the language. `Result` error payload for stdlib is `String` in v0.2–v0.5; structured error enums are deferred. |
| `String` | literals, `len(s)`, `byte_at(s, i)`, `slice(s, start, end)` (checked), `+`, content `==`/`<`/`<=`/`>`/`>=`, `to_i64(s) -> Option<i64>`, `to_f64(s) -> Option<f64>`, `from_byte(c: i64) -> String`, `join(v: Vec<String>, sep: String) -> String`; `to_string(x)` for `i64`/`f64`/`bool`; `starts_with`/`ends_with`/`contains` optional only if needed by stage1 (add when used, not speculatively). |
| `Vec<T>` | `Vec::new()`, `Vec::with_capacity(n)`, `push(v, x)`, `pop(v) -> Option<T>`, `len(v)`, `is_empty(v)`, `get(v, i) -> Option<T>`, `v[i]` (checked), `set(v, i, x)`/`v[i] = x`, `clear(v)`. Mutating ops require a `var` first argument (see §4). |
| `Map<K, V>` | `Map::new()`, `insert(m, k, v)`, `get(m, k) -> Option<V>`, `contains_key(m, k)`, `remove(m, k) -> Option<V>`, `len(m)`; deterministic iteration order (insertion order) required by the determinism principle. Key types in v0.3–v0.5: `String`, `i64`; generic keys land with traits after bootstrap. No `Set` needed (use `Map<K, ()>`/`Map<K, bool>`). |
| Console | `print(x)` (existing; newline-terminated, accepts scalar/String), `eprint(x)` (stderr, newline-terminated). No format mini-language; build messages with `+`, `to_string`, and `join`. |
| Files | `read_file(path) -> Result<String, String>`, `write_file(path, contents) -> Result<(), String>`, `remove_file(path) -> Result<(), String>`. Binary/append/read-line/metadata/directory APIs deferred. |
| Process / env / exit | `args() -> Vec<String>`, `get_env(name) -> Option<String>`, `exit(code: i64)` — recognized by the checker as diverging (no general never type needed; `exit` is the one built-in divergence), `run_process(prog: String, args: Vec<String>) -> Result<RunResult, String>` with `RunResult { code: i64, stdout: String, stderr: String }`. `run_process` is required so the self-hosted compiler can invoke `cc` and capture its diagnostics; no shell expansion, no async/pipes/signals. |
| Diagnostics / test helpers | `assert(cond: bool, msg: String)` and `assert_eq(a, b, msg: String)` (built-ins; failure aborts with a stable runtime code); `vice test` discovers and runs top-level `fn test_*(...) -> ()` functions in deterministic `(module, source order)` order, snapshot-friendly output. No external test framework, no test attributes/macros. |
| Panics / formatting | No `panic` language construct; runtime checks (out-of-bounds, division by zero, assertion) abort with stable `E07xx`/`E06xx` codes and exit 1. Compiler formats its own diagnostics from `String` concatenation. |

**Status (implemented):** the console, file IO, process/env/exit, `assert`/`assert_eq`, collection/string APIs and `vice test` `fn test_*` discovery above are implemented. Post-v0.6 adds bundled Vice-source libraries in `libs/` installed to `~/.vice/libs/` (`math`, `io`, `string`, `fs`, `path`, `time`, `random`, `os`, `collections`, `convert`), resolved by the loader after the project directory (`VICE_LIBS` overrides the libs root for development), plus `vice.toml` `[deps]` validation (manifest projects may only import declared bundled libraries and each dependency must exist; versions/registry still deferred). Networking/packages remain out of scope.

Notes: the stage1 compiler may hand-roll a tiny parser for its own `vice.toml` (e.g. line-based key/value); a general TOML parser is not required. The compiler invokes host tools by fixed name: GNU `as`, linker driver `cc`, plus `find`, `mktemp`, `env`, and `rmdir` for project formatting, temporary paths, subprocess environment control, and cleanup; `CC` is not read. `/tmp`, `/dev/stdout`, and `/dev/stderr` are assumed (Linux x86-64). Both stage0 and stage1 hardcode `as`/`cc`.

### Explicitly out of scope (deferred)

- Trait-based generic collections/formatting (`Display`, `Debug`, `Ord`, `Hash`), iterator/closure-based collection APIs; `Set`, deque, priority queue, sorted-map variants; sorting helpers until traits/closures exist.
- Unicode text (char iteration, normalization, case folding, grapheme clusters), regex, locale, date/time, RNG, compression, crypto, encoding libraries, JSON/TOML/YAML parsers, logging frameworks, CLI-arg parser libraries.
- Networking/HTTP/TLS, threads/async/channels, sockets, process pipes/shell expansion, directory traversal/metadata/file watching, temp-file creation APIs (stage1 can use output paths/TMPDIR), memory introspection, FFI/`unsafe` (v0.6).
- Pretty-printing/error-reporting framework, backtrace machinery, benchmark harness in stdlib.
- Package manager, dependency resolver, registry, lockfiles.

### Package/ecosystem policy (deferred until after v0.5)

- **Until v0.5:** a project is one `vice.toml` plus `src/`; imports resolve only within the project and the bundled stdlib; no external packages, no dependency graph, no registry, no vendoring mechanism, no build scripts or plugins. The stdlib ships with the toolchain binary (source embedded or installed alongside).
- **After v0.5 fixpoint:** the owner will decide registry, versioning/semver rules, lockfile, and vendoring. Any proposal must pass the §7 language-surface gate, preserve the single-binary/no-build-scripts/no-macros principles, and not require incremental compilation or package-specific codegen. This document makes no ecosystem commitment beyond that deferral.

**Risks:** `String`/`Vec` byte-oriented APIs are enough for the compiler but not ergonomic for general text; that is intentional until post-bootstrap. `Map` with only two key types in v0.3–v0.5 means some generic compiler code will need hand-written specializations or `Map<String, i64>` conventions; stage1 should keep its symbol tables to `String`/`i64` keys. `run_process` is an OS boundary with platform-specific error messages; its `Result<String, String>` is stable enough for v0.5 but may become a structured error enum later (a breaking stdlib change, acceptable before 1.0).

---

## 7. Language surface growth policy

**Decision:** No feature enters Vice unless it passes the six-point gate below and the owner approves it; non-bootstrap features are deferred by default, and every accept/defer/reject decision is recorded in this document.

### PR / design-proposal checklist (paste into the proposal)

1. **Bootstrap or milestone need.** Which concrete milestone (v0.2–v0.5) and which file/feature is blocked without it? Name the blocker. "Ergonomics", "other languages have it", or "agents might like it" are not bootstrap needs; if there is no need before v0.5, the default verdict is **DEFER**.
2. **Long-term goal fit.** Does it preserve: explicit over implicit; no hidden control flow; determinism (no hash-order-dependent output, fixed evaluation order); regularity/small grammar; no borrow checker in the default mode; no tracing GC in the default mode; no cycle collector; no macros/procedural codegen; no operator overloading; single toolchain binary; easy stage1 implementation? Any conflict must be listed explicitly and approved by the owner; hidden conflicts are grounds for rejection.
3. **Compile-time cost.** Estimate the added parse/check/lowering work and whether it adds a pass, cross-module analysis, or monomorphization blow-up; state the expected effect on the §5 budget (and include a measurement when v0.3+ measurement exists). Features that add a whole-program analysis for a convenience fail unless bootstrap-blocking.
4. **Memory-model cost.** Classify every new value form: trivial or owned; where `dup`/`drop` are inserted; interaction with COW/uniqueness; can it create cycles or aliasing? If it needs new IR ownership ops or a runtime change, say which and update §1. Features that require mutable references, hidden sharing, or a cycle collector fail the gate.
5. **Exit / deferral plan.** What existing primitive/stdlib function does it replace or could replace it? If accepted as a stopgap, when and how is it removed or superseded? If deferred, what is the concrete trigger that reopens it? If rejected, record the reason here so it is not re-proposed blindly.
6. **Surface and test obligations.** Update `docs/grammar.ebnf` (the parser must follow it), assign any new stable `Exxxx` code, add golden tests, make `vice fmt` idempotent on it, update `vice.md`/this file, and check determinism. No user-visible feature flags: an accepted feature ships fully supported; otherwise it stays deferred.

### Verdicts and hard rules

- **ACCEPT:** only with owner approval, a named milestone, and the checklist completed; recorded as a dated entry in this file.
- **DEFER:** default outcome for anything not blocking v0.5; record the feature, the reason, and the revisit trigger (e.g. "post-v0.6 if profiling shows…").
- **REJECT:** syntax sugar with no bootstrap need, operator overloading, user-definable macros/procedural codegen, implicit conversions/globals, exceptions, null, build scripts/plugins, default borrow checking, default tracing GC, or anything that makes iteration/diagnostics nondeterministic.
- **Prefer library over syntax; prefer existing primitive over new type; prefer desugaring in lowering over a new checker/lowering special case.**
- **Post-v0.5 fixpoint:** stage1 is the development line; frozen stage0 stays as the offline bootstrap and semantic oracle. Any addition must keep the byte-identical stage0→stage1→stage2→stage3 fixpoint and parity tests passing and be implementable in the bootstrap subset (stage1's own source avoids traits and closures even though the language and stage1 compiler support them). Grammar/semantic changes require explicit user approval, a documented update to the frozen stage0 baseline, and `git tag -f stage0-freeze`; never change stage0 silently. Stage1's x86-64 backend/runtime is authoritative; the frozen stage0 copy is kept only for bootstrap/oracle parity and any approved change follows the same baseline-retag process.

**Risks:** the checklist is process, not enforcement; without owner discipline features can still creep in via "bootstrap emergencies". Keep accepted features as dated entries in this file and re-audit at each milestone; if a feature was accepted as a stopgap without an exit, remove it or record why the exit was cancelled.

---

## 8. v0.2 foundations: types, spans, project entry

**Decision:** Lock the three cross-cutting shapes below before v0.2 features land. They are the only structural prerequisites; nothing else from v0.2 is built ahead of the first feature that needs it.

### Type representation (implemented v0.2–v0.4)

- Resolved types use the recursive `ast::Ty` enum (`I64`, `F64`, `Bool`, `Unit`, `String`, `Struct`, `Enum`, `Array`, `Vec`, `Map`, `Fn`, `Var`, `Error`) rather than a separate interned `TypeTable`; there is no `TypeId` or `DefId` layer in the implementation.
- Composite types carry their structural arguments directly (`Struct(name, args)`, `Enum(name, args)`, `Array(elem, len)`, `Vec(elem)`, `Map(key, val)`, `Fn(params, ret)`).
- The parser keeps syntax-level type spellings (`Ty::Named`, `Ty::Var`); the checker resolves declarations and annotations to concrete `Ty` values. Type equality is structural (`PartialEq`/`ty_key`), and monomorphization uses `(MonoKind, generic name, Vec<Ty>)` cache keys with a deterministic collision-checked concrete name (`base__g<hash>`).
- Declarations are tracked by canonical name in checker maps (`sigs`, `structs`, `enums`, `generic_funcs`, `generic_structs`, `generic_enums`, `trait_defs`, `impls`) with module prefixing from the loader; there are no `DefId` allocations.
- Inference failures use `Ty::Error` to suppress cascades; unresolved type variables and generic arguments are solved bidirectionally before instantiation.

### Spans

- Tokens and AST nodes carry `Span { start, end }` as half-open byte offsets into the source. Phases build diagnostics with byte spans only.
- `LineIndex` (built once per source from newline positions) converts offsets to 1-based line and character column at the `check_source`/`run_source` boundary. `Diag` keeps `line`, `col`, `end_line`, `end_col` for human and NDJSON output; the v0.1 JSON shape is unchanged. Serializing byte offsets later is additive.
- Implemented in `src/lib.rs`, `src/lexer.rs`, `src/parser.rs`, `src/checker.rs`, and `src/loader.rs`; the old interpreter was removed when the native backend landed.

### Project entry and modules

- Keep `check_source(src)` / `run_source(src, out)` as the single-file convenience used by tests and embedding.
- The project layer (`src/loader.rs`) loads an entry file and its sibling `<mod>.vc` imports per `docs/syntax.md`, rejecting cycles, and produces a combined source with module-prefixed names (`module$Item`); `check_file` / `run_file` wrap the result. Each module keeps its source and `LineIndex`; imports resolve to sibling `<mod>.vc` files in the entry file's directory.
- The CLI `vice check <file>` / `vice run <file>` calls the file-based API; a single file is a one-module project. Diagnostics from all modules share `MAX_DIAGS`, ordered by module load order (entry, then imports deterministically) and source order within a module; `SourceMap::resolve` in `src/loader.rs` maps spans back to each module's `LineIndex` and adds an `in module \`<file>\`` note to diagnostics from non-entry modules.
- `vice.toml` (flat `name`/`version`/optional `entry`, default `src/main.vc`) and manifest-aware `check|run|build|test|fmt` are implemented in v0.4 (`src/manifest.rs`). Persistent/incremental caches remain deferred.


---

## 9. Native x86-64 backend replaces the interpreter and C99 target

**Decision:** v0.1 now compiles directly to native x86-64 machine code. The tree-walking interpreter is removed; `vice run` compiles to a temporary executable and runs it, and `vice build <file> [-o <out>]` writes the executable. No C source is generated.

### Current implementation

- `src/backend.rs` lowers the checked AST (every `Expr` carries its resolved `Ty`) to GNU assembler AT&T syntax, then invokes GNU `as --64` and links the object with the system `cc` driver (linker only, against libc). External tools required: `as` and `cc`.
- Internal calling convention: all arguments are pushed left-to-right as 8-byte slots (with stack-alignment padding before the args so callee offsets stay fixed); user functions return in `%rax` (scalars/bools/string pointers/unit) or `%xmm0` (`f64`). Generated code uses libc for `printf`, `strcmp`, and runtime diagnostics (`getenv`, `dprintf`, `exit`).
- IR: `src/ir.rs` defines a typed three-address CFG (`IrProgram`/`IrFunc`/`BasicBlock`/`Inst`/`Terminator`) over named slots (no SSA/phi). Slots carry `Ty`; instructions cover typed constants, moves, `Dup`/`Drop`, unary/binary ops with source spans, calls, and print. `IrProgram::verify()` runs on every lowering.
- Ownership/RC: lowering emits the ownership-free typed CFG, then a liveness-based pass inserts `Dup`/`Drop`. Backward dataflow computes live-in/live-out over owned slots; last-use consuming reads transfer ownership without a `Dup`, earlier consuming reads and repeated consuming args get a `Dup`, dead borrow results and dead definitions are dropped, and edge blocks drop values that die on only some CFG edges (branches, loops, early returns). Function calls consume owned arguments; returns transfer ownership. The assert-based ownership verifier runs on every lowering and rejects double drops, use-after-drop, overwrites of live owned slots, missing dups, and leaked owned values at return. It covers every owned type (`String`, `Vec`, `Map`, arrays, structs, enums, closures).
- Runtime: owned values are heap objects with a 16-byte header `{rc: u64, ops_ptr}` followed by a type-specific payload (String payload `{len, bytes, NUL}`); `vice_obj_new`/`vice_obj_free` add the v0.6 small-object pool/free-list allocator. Generated helpers provide string/collection operations, `vice_dup`, `vice_drop` (dispatches to the type's payload drop at rc 0), `vice_is_unique`/`vice_cow` (COW/uniqueness in-place mutation), structural equality, printing, and IO/process builtins. String literals are `.rodata` templates copied into fresh heap objects on evaluation. Slots are 8-byte words; scalars are copied, owned values are RC pointers. There is no tracing GC; safe values cannot form cycles.
- Runtime checks currently emitted: integer `/` and `%` (`E0601`), checked indexing/byte access (`E0701`), string slicing (`E0702`), assertions (`E0703`), invalid numeric conversion/capacity (`E0704`) call generated stubs that print human or JSON diagnostics (when `VICE_JSON` is set by the CLI `--json` run mode) and exit 1. `E0602` is reported by the library runner on output-write failure.
- Known shortcuts/status: float `print` uses `printf("%.15g\n")` rather than shortest-round-trip formatting; ownership/drop/COW lowering covers all owned types (`String`, `Vec`, `Map`, arrays, structs, enums, closures) and includes the v0.6 optimizations above; static Perceus reuse specialization is deferred until the >2.0x trigger. Recursive drop may still overflow on very deep values.

### v0.6 performance/ownership additions

- Compact 16-byte object header `{rc, ops_ptr}` with type-specific ops tables; String payload length/bytes moved accordingly.
- Two-variant enums with one unit and one payload variant (Option, user `Maybe`/`Tree`/`List`) use a tagless payload layout and a static unit singleton; other unit variants also use static singletons. Pattern checks compare against the singleton pointer for tagless enums.
- Specialized per-type drop/clone/eq helpers skip scalar fields, handle tagless enums without tag dispatch, and guard scalar drop slots; generated code inlines the uniqueness check before COW clone calls.
- Builtin non-mutating calls (`len`, `get`, `contains_key`, `to_string`, `join`, `read_file`, `assert*`, `run_process`, etc.) borrow owned arguments; ownership lowering no longer inserts `dup`/`drop` pairs around them. Mutating builtins keep the consuming receiver convention.
- Small-object pool allocator (`vice_obj_new`/`vice_obj_free`) reuses freed objects by 8-byte size class up to 256 bytes from 1 MiB bump chunks; larger objects/data buffers still use libc malloc/free/realloc.

### Consequences

- Memory safety/RC goals have a real native execution path: heap/RC runtime for all owned types (`String`, `Vec`, `Map`, arrays, structs, enums, closures), liveness-based last-use ownership lowering with a verifier, COW/uniqueness in-place mutation, and the v0.6 ownership/drop optimizations. Static Perceus reuse specialization remains deferred until its documented >2.0x trigger.
- `docs/grammar.ebnf`, `docs/errors.md`, `vice.md`, and `README.md` describe the native backend; C99-specific details in §1 are retained only as historical design notes.
