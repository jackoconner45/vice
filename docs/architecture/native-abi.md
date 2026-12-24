# Native calling convention, layouts and ownership

The [x86-64 emitter](../../compiler/src/x86_64.vc), [emitter helpers](../../compiler/src/emitter.vc)
and [runtime](../../compiler/src/runtime.vc) share one convention. All
instruction sources are readable GNU assembly strings; data directives
(`.quad`, `.skip`) describe data, not encoded instructions. See
[the architecture guide](compiler.md) for the compiler pipeline and
[the ownership decision](../decisions/ownership.md) for source semantics.

## Generated function calls

Each lowered `IrFunc` becomes a native function with a mangled label. The
function builds a 16-byte-aligned frame on `%rsp`; it does not use a frame
pointer. Slots use up to five callee-saved registers `%rbx`, `%r12`, `%r13`,
`%r14` and `%r15`. For functions containing owned slots or a loop, `emit_func`
computes all-slot liveness, colors the interference graph in descending
use-count order so non-overlapping slots share registers, and coalesces
conflict-free `Mov` copies into the same register. Other scalar-only functions
keep the original top-five selector for slots used more than twice. Signed
division and remainder by a compile-time constant positive divisor of two or
more use a Granlund-Montgomery magic multiply and shift; other divisors keep
the checked `cqto; idiv` path. Single-definition
single-use slots folded or forwarded into consumers are excluded from
register weights, so unused prologue saves are skipped. The prologue saves
the distinct colors used, 0 to 4, at `0(%rsp)` upward. Remaining slots are
eight-byte words at `frame - 8 * (i + 1)(%rsp)`, where `frame` is
`((stack_slots * 8 + saved * 8 + 23) / 16) * 16 - 8`. The epilogue restores
the saved registers, adds `frame` to `%rsp` and returns.

- The caller passes the first six argument words in `%rdi`, `%rsi`, `%rdx`,
  `%rcx`, `%r8` and `%r9`. Remaining arguments are pushed from argument 6
  upward; the stack is padded by eight bytes first when the extra count is
  odd, keeping `%rsp` aligned at calls.
- The callee copies register-passed arguments into their parameter slots.
  Argument `i >= 6` is loaded from `frame + 8 + 8 * (n - 1 - i)(%rsp)`.
  Closure calls pass the closure pointer as argument 0 in `%rdi`.
- A result returns in `%rax`; `f64` returns in `%xmm0`. Constant returns and
  zero-argument unit-variant constructors load directly into `%rax`. Unit
  results zero `%rax` (or `%xmm0`). `Unreachable` terminates with `ud2`.
- Runtime helpers (`vice_*`, `vtype_t*`, lambda helpers) use the System V
  AMD64 integer argument registers (`%rdi`, `%rsi`, `%rdx`, `%rcx`, `%r8`,
  `%r9`), `%rax` for integer results and `%xmm0` for floating-point results.
  They follow libc ABI expectations for stack alignment and callee-saved
  registers.

The emitter folds immediate operands into arithmetic and comparisons, forwards
scalar binary results into a following call argument, return or branch, omits
same-location `Mov` copies and jumps to the next block, and inverts branches
to fall through. Struct and enum allocations up to 256 bytes try the free-list
and bump fast paths inline with the slow path out of line, and `len` reads
object lengths directly for `String`, `Vec<T>` and `Map<K, V>`.

## Managed value layouts

A managed value is a pointer to a heap object. Generic objects begin with a
16-byte header: reference count at offset 0 and type operations pointer at
offset 8, with payload fields from offset 16. `String` and user-defined enums
use a compact 8-byte header that stores only the reference count at 0 and
starts payload at +8. `Option` and `Result` retain the generic header. The
operations table has six function words in this order: `dup`, `drop`, `clone`,
`eq`, `payload_drop`, `singleton`.

| Value | Payload layout |
|---|---|
| `String` | compact header: length at +8; bytes at +16 followed by a NUL byte; allocation size 17 + length |
| `[T; n]` | generic header: length at +16; elements at +24 + 8*i; allocation size 24 + 8*n |
| `Vec<T>` | generic header: length at +16, capacity at +24, data pointer at +32, element operations pointer at +40; object size 48 |
| `Map<K, V>` | generic header: length at +16, entry capacity at +24, entries pointer at +32, key operations pointer at +40, value operations pointer at +48, hash function pointer at +56, bucket pointer at +64, bucket capacity at +72; object size 80; entries are 16-byte key/value pairs in insertion order and buckets hold 1-based entry indices |
| Struct | generic header: fields at +16 + 8*i |
| Enum | user-defined enums have a compact tagged form: tag at +8, payload fields at +16 + 8*i; compact tagless two-variant enums store payload fields at +8 and represent the unit variant by a static one-word singleton pointer. `Option`/`Result` retain the generic header: tag at +16 with payload at +24 when tagged, or tagless payload at +16 with a two-word singleton |
| Closure | generic header: call target at +16, captured words at +24 + 8*i; allocation size 24 + 8*captures; the closure parameter occupies slot 0 |

Every owned type except `Fn` also emits a `vtype_t*_fulldrop` wrapper that
decrements the reference count and jumps to the type's `_drop` helper only when
the count reaches zero. Generated `Drop` sites inline the decrement and call
the `_drop` helper only when the count reaches zero; operations tables use the
typed wrapper, so compact objects without an operations pointer still drop
correctly. Fixed-size drop helpers for objects up to 256 bytes push directly
onto the size-class free list; owned vector drop loops keep state in
callee-saved registers and inline small String frees, and other element drop
loops inline the decrement check.
`vice_vec_push` has a leaf fast path for unique vectors with spare capacity,
and generated push calls inline the same unique-capacity check before falling
back to the helper.
`vice_str_join` keeps loop state in callee-saved registers, copies short
elements and single-byte separators inline, and uses `memcpy` for longer runs;
`vice_i64_to_string` inlines the small-object
allocation and copies up to eight digits with one 8-byte store. A single unit
tagless value uses a static singleton pointer.

Small objects up to 256 bytes use the runtime free lists and a bump pool;
larger objects use libc allocation. The runtime frees returned pool blocks
through the same size-class free lists. Scalar values (`i64`, `bool`,
`()`) stay in slots; `f64` is stored in slots and moved through `%xmm0`.
Two-variant tagless layouts are detected by pointer comparison with the
static unit singleton; pattern tests branch on that comparison directly
instead of materializing a tag boolean, so constructors, patterns and type
helpers must agree on that representation.

## Ownership transfers

The `owned` flags cached in `IrFunc.owned` mark slots whose values hold a
managed reference. The ownership pass makes every path balance references:

- Passing an owned slot to a consuming call transfers it to the callee.
  If the value is still needed afterwards, lowering precedes it with `Dup`.
  Nonmutating builtins borrow through `call_borrows`; mutating calls take a
  receiver input slot, consume it, and define a receiver output slot plus an
  optional result slot.
- A function call's owned arguments are consumed and an owned return value
  transfers to the caller's destination slot. Owned parameters belong to
  the callee and must be dropped or returned; an `owned` return value
  transfers back to the caller. Parameters declared `borrow` are non-owning
  slots: call sites pass a borrow mask on the IR call so the caller retains
  and releases its reference, while the callee may read but not retain it.
  `inout` parameters consume the argument and return updated values through
  the ordinary return path (a single unit-returning `inout` returns the value
  directly; other shapes use an internal result struct). An `unpack_struct`
  instruction moves all owned fields out of that temporary shell without
  reference-count increments and frees only the empty object allocation.
- `Drop` releases a live reference and clears its slot, with generated sites
  decrementing inline and branching to the type drop helper at zero. `Dup`
  increments the reference count and defines a second owned slot. `Mov` of an owned value
  transfers the reference to the destination, requiring it to be live.
  Closure captures consume owned captured values; the closure object itself
  is owned and released with the normal rules.
- Branch joins and loop back edges require identical ownership state on all
  incoming paths. Early returns must release every live owned slot (except
  the transferred return value). `VICE_VERIFY_IR=1` enables the
  [verifier](../../compiler/src/verify.vc) that checks these invariants before
  emission; its self-tests cover malformed IR, repeated arguments, joins,
  loops, closures, mutation and early returns.
- Source-level writes use value semantics: unique receivers mutate in place,
  while shared receivers call `vice_cow` to copy first. Reference counts can
  be shared by ordinary assignment, capture and repeated reads; cleanup is
  recursive when a count reaches zero, so very deep values can exhaust the
  native stack.

## Terminal runtime helpers

Stage1 emits an extra runtime block only when a program uses an extra builtin.
It contains the existing console/file/time helpers plus the terminal helpers
for `tty_enter_raw`, `tty_restore`, `read_byte`, `flush_stdout`, `term_cols`
and `term_rows`. These builtins are Stage1-only; the frozen Rust stage0
compiler does not need them because the compiler source uses only the core
runtime subset, so the bootstrap fixpoint is unchanged.

The raw-mode helper saves a 64-byte zeroed copy of Linux x86-64 `termios`
(whose real size is 60 bytes) in `.bss`, applies `cfmakeraw`, and registers one
`atexit` handler. Restore flushes stdout, writes an ANSI reset/show-cursor/
leave-alternate-screen sequence with a single `write(1, ...)` only when stdout
is a terminal, then restores `termios` and clears the saved flag. `read_byte`
uses `poll` with a `pollfd` on fd 0 and returns `-1` timeout, `-2` EOF and `-3`
error; `term_cols`/`term_rows` issue `TIOCGWINSZ` (`0x5413`) on stdout then
stdin. The implementation is deliberately POSIX/xterm-oriented and Linux
x86-64-specific like the rest of the native runtime.

## Network runtime helpers

Stage1 appends the network helpers to the extra runtime block when a program
uses the `net_*` builtins. TCP uses `vice_tcp_open`, `vice_tcp_accept`,
`vice_tcp_read`, `vice_tcp_write`, `vice_tcp_close` and `vice_tcp_port`; UDP
uses `vice_udp_open`, `vice_udp_send`, `vice_udp_recv`,
`vice_udp_recv_from`, `vice_udp_send_to`, `vice_udp_peer` and
`vice_udp_peer_port`; DNS uses `vice_dns_resolve`. They call libc socket
functions (`getaddrinfo`, `socket`, `setsockopt`, `bind`, `listen`, `connect`,
`accept`, `recv`, `send`, `sendto`, `recvfrom`, `getsockname`, `inet_ntop`,
`close`, `freeaddrinfo`), so Linux resolves IPv4, IPv6 and DNS names through
the system resolver. Listeners and bound UDP sockets set `SO_REUSEADDR`.
Descriptors are plain `i64` values returned inside `Result` objects;
`libs/net.vc` wraps them as `tcp_*`/`udp_*` helpers. TCP reads clamp to 1 MiB
and writes use `MSG_NOSIGNAL` (`0x4000`) in a full-write loop; UDP datagrams
clamp to 64 KiB, and `vice_udp_recv_from` stores the most recent sender's
address and port in `.bss` for `udp_peer`/`udp_peer_port`. `vice_dns_resolve` collects numeric addresses with `inet_ntop` into a
newline-separated string in a growth buffer. `net_misc_runtime` adds
`vice_bytes_slice` (bounds-checked raw byte copy), `vice_poll_readable` (a
single-descriptor `poll` using `POLLIN` and optional timeout), and
`vice_random_bytes` (`getrandom` into a buffer returned as
`Result<String, String>`). Base64, SHA-1, URL/query helpers, HTTP/1.1, SSE and
WebSocket codecs live in `libs/net.vc` on top of these primitives. The frozen
stage0 compiler source does not use these builtins, so the fixpoint is
unchanged.

## Emitted assembly checks

Generated assembly is checked through native execution in
[conformance](../../scripts/conformance.sh),
[differential parity](../../scripts/differential_test.sh), the golden
programs and the [runtime benchmarks](../../bench/results/RESULTS.md);
the bootstrap gate also runs the same compiled programs with the verifier
enabled. [The source check](../../scripts/check_asm.py) rejects encoded
instruction templates in `compiler/src` so runtime sources stay readable.
There is no separate assembly-generation step to test.
