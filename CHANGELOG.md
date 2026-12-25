# Changelog

## Unreleased

- Phase C adds scalar replacement for non-escaping scalar-only structs.
  Lowering keeps local field values in scalar slots when an aggregate never
  escapes, preserves copy and mutation semantics, and mirrors the transform in
  frozen stage0. A 2,000,000-iteration struct-read microbenchmark improved by
  about 73%, with the bootstrap fixpoint, conformance, differential parity and
  compile budgets passing.

- Agent-ergonomics Phase B syntax is implemented: `for` loops over integer
  ranges, arrays, `Vec` and `Map`; named and literal-default arguments;
  string interpolation, raw strings and multiline strings; scope-exit `defer`;
  and `?` propagation for `Option`. Includes formatter support, diagnostics,
  language reference updates and native runtime tests.

- Further execution and memory optimizations: constant-bound, affine, modular and push-fill loops unroll with cloned per-iteration slots and batched vector pushes; enum construction batches bump allocation; signed division/remainder strength reduction covers Mersenne divisors; a sixth callee-saved register, direct boolean branches, set-to-load forwarding and consuming-destructure fast paths shorten code; vector growth uses aligned hugepage buffers and specialized drops; string map lookup/insert and raw get-match fusion share an epoch-validated entry cache; integer formatting, small-string interning and string join use fixed-digit and unrolled fast paths. The frozen stage0 baseline was refreshed to match ([native decision](docs/decisions/native.md#stage0-baseline-update-for-execution-and-memory-optimization-pass)).

- Recorded optimizer experiment outcomes for agent-ergonomics §4.2: loop-invariant
  hoisting, canonical-loop bounds-check elimination, and general small-function
  inlining/`#[inline]` were measured as regressions and removed; scalar
  escape-analysis replacement passed tests and benchmarks but requires an
  approved stage0 baseline refresh to preserve the bootstrap fixpoint. See
  [the decision record](docs/decisions/optimizer-experiments.md).
- Multi-parameter `inout` calls and non-unit `inout` results unpack their
  internal result struct without reference-count duplication or per-field
  drops; the temporary shell is freed directly after owned fields transfer.
- Function parameters accept explicit transfer effects: `borrow` (borrow
  without retaining), `own` (explicit consuming transfer) and `inout` (mutable
  write-back parameter). Call sites enforce mutable variable arguments for
  `inout` and reject moving/retaining borrowed values; closure parameter
  effects report `E0114`, and effect misuse reports `E0205`.
- `vice test --json` reports per-test names, status, duration and captured
  stdout/stderr in a schema 1 object, running each test separately so failures
  keep their captured output. `vice bench --json` runs the checkout benchmark
  harness and prints schema 1 environment and workload medians.
- `vice build --emit=asm|ir` retains readable GNU assembly and typed IR next to
  the output as `<output>.s` and `<output>.ir`.
- `vice --json=1` emits diagnostic schema 1, adding `"schema":1` to every
  diagnostic object including runtime errors. Plain `--json` keeps the
  unversioned object for byte parity with frozen stage0. `vice explain
  [--json] CODE` prints the documented rule and reference anchor for a code.

- Signed division and remainder by a compile-time constant positive divisor
  of two or more use magic multiply and shift instead of `idiv`, and
  scalar-only functions with loops use liveness register coloring. Paired
  measurements put `compute_loop` at 1.10x C, down from 3.45x, with RC
  workload ratios unchanged. The frozen stage0 baseline was refreshed to
  match.

- Runtime error stubs intern their human-readable and JSON text with other
  string literals, so duplicate stubs share one read-only string and the
  frozen stage0 bootstrap fixpoint holds.

- `vice doc [--json]` lists function, struct, enum, trait and implementation
  declarations with signatures, declared types and source locations. The JSON
  output is a versioned module index for agent and editor tooling.

- `todo("reason")` typechecks as any type and reports the reason in an
  `E0413` warning during `vice check`. `build`, `run`, `test` and
  `--deny-warnings` reject holes.

- `vice check --all` checks every non-generic function body in the loaded
  modules, including bodies unreachable from `main` or test roots.
  `--deny-warnings` makes `vice check` exit 1 when it reports a warning.

- Execution and memory optimizations: non-`f64` slots use callee-saved
  registers with liveness reuse and `Mov` coalescing, single-definition
  single-use slots folded or forwarded into consumers are excluded from
  register weights so unused registers are not saved, frames only reserve
  stack-resident slots, blocks are laid out in trace order for fallthrough,
  owned-field reference duplication and typed drop checks are inlined,
  fixed-size drop helpers push directly onto the free list, tagless enum
  matches branch directly on the singleton pointer, constant and zero-argument
  singleton returns are emitted directly in `%rax`, vector pushes and element
  drop loops have inline fast paths, vector push fast paths are inlined at
  call sites, owned vector drops keep loop state in registers and inline
  small string frees, string joins keep loop state in registers and copy short
  elements and single-byte separators inline, integer string conversion uses an inline
  small allocation and 8-byte copy for short results, small pure scalar
  self-recursive functions inline one
  level, and string-map lookup/get plus bucket growth use leaf fast paths and
  free replaced bucket tables.

- Further execution and memory optimizations: template-based self-recursive
  scalar inlining uses a bounded four-level expansion, dead unit-result stores
  are elided, `Div`/`Rem` constant divisors are folded without materializing
  dead constants, enum/struct construction stores fields directly, small
  functions shrink-wrap scalar and tagless-singleton early returns,
  `Unary(Not)` branches test their source directly, inline object allocation
  prefers bumping with a cold free-list fallback, short string map keys skip
  the hash finalizer, integer-to-string converts two digits per multiply, and
  unreachable blocks are omitted from assembly. The frozen stage0 baseline was
  refreshed to match ([native decision](docs/decisions/native.md#stage0-baseline-update-for-codegen-and-runtime-cleanup)).
- The compiler backend retains the accumulated execution and memory
  optimizations; the maintainer approved refreshing the frozen stage0 baseline
  to match its codegen, layouts, calling convention and runtime helpers
  ([native decision](docs/decisions/native.md#stage0-baseline-update-for-optimized-codegen-and-runtime)).
- The bundled `net` library gains the remaining foundational protocol layers:
  socket readiness polling (`wait_readable`), random bytes, Base64 and SHA-1
  helpers, URL/query helpers, binary-safe `bytes_slice`, plain HTTP/1.1
  request/response parsing and building with chunked transfer coding and
  client/server helpers, Server-Sent Events formatting/parsing, and RFC 6455
  WebSocket handshake, framing, masking and message assembly. The
  [web_chat example](examples/web_chat/) serves a WebSocket chat UI on port
  5050 with a `--tcp`/`--udp` relay transport switch, covered by
  `tests/integration/web_chat.py`.
- The bundled standard library adds `net` for TCP and UDP networking plus
  DNS resolution over IPv4/IPv6: `tcp_listen`, `tcp_connect`, `tcp_accept`,
  `tcp_read`, `tcp_write`, `tcp_close`, `tcp_port`, `udp_bind`,
  `udp_connect`, `udp_send`, `udp_recv`, `udp_send_to`, `udp_recv_from`,
  `udp_peer`, `udp_peer_port`, `udp_port`, `udp_close`, `resolve`,
  `resolve_first` and `split_lines`, backed by stage1 socket runtime helpers
  and covered by `tests/stdlib/net_test.vc`.
- The bundled standard library adds a native terminal UI toolkit in
  `libs/tui.vc`: raw/alternate-screen lifecycle with exit cleanup, 256-color
  styling, strict UTF-8 and width-aware cell screens, key decoding/input,
  declarative row/column/box/wrap layout, and a diff renderer. Terminal
  primitives are documented in the language reference and exercised through
  unit and PTY integration tests.
- The active compiler is split into flat modules under `compiler/`, with
  readable GNU assembly runtime/emit sources, an IR ownership verifier behind
  `VICE_VERIFY_IR=1`, iterative deep destruction (with the approved stage0
  runtime baseline refresh), UTF-8-safe string search and bounded numeric
  edge cases.
- Tests are grouped by language, diagnostics, runtime, compiler, stdlib,
  integration and regression; benchmarks include large-map scaling and a
  compute-throughput report; generated property tests, bootstrap
  reproducibility and release/install checks are automated.
- Compatibility, deprecation and release rules are recorded in the
  [decision records](docs/decisions/compatibility.md); tooling scalability is
  evaluated in [tooling decisions](docs/decisions/tooling.md).
- `vice create NAME` generates a project with a manifest and a runnable entry file.
- Concurrent builds, runs and tests use private temporary directories under
  `TMPDIR` or `/tmp`. The compiler no longer writes a sibling `.vobj` cache.
- Contributors can run the same [validation commands](docs/development/validation.md)
  locally and in CI using `./dev`.

## v0.6.0

The [v0.6.0 tag](https://github.com/jackoconner45/vice/tree/v0.6.0) includes
the self-hosted Linux x86-64 compiler, shell installer, ten bundled libraries
and manifest dependency checks. Programs can use generic functions, traits,
closures, pattern matching and copy-on-write collections. The CLI provides
native builds, execution, type checking, formatting, test discovery and
JSON diagnostics.
