# Native calling convention, layouts and ownership

The [x86-64 emitter](../../compiler/src/x86_64.vc), [emitter helpers](../../compiler/src/emitter.vc)
and [runtime](../../compiler/src/runtime.vc) share one convention. All
instruction sources are readable GNU assembly strings; data directives
(`.quad`, `.skip`) describe data, not encoded instructions. See
[the architecture guide](compiler.md) for the compiler pipeline and
[the ownership decision](../decisions/ownership.md) for source semantics.

## Generated function calls

Each lowered `IrFunc` becomes a native function with a mangled label. A
stack frame stores slot `i` at `-8 * (i + 1)(%rbp)` and reserves
`((slots * 8 + 15) / 16) * 16` bytes, keeping `%rbp` alignment for calls.
Slots are always eight-byte words.

- The caller passes the first six argument words in `%rdi`, `%rsi`, `%rdx`,
  `%rcx`, `%r8` and `%r9`. Remaining arguments are pushed from argument 6
  upward; the stack is padded by eight bytes first when the extra count is
  odd, keeping `%rsp` aligned at calls.
- The callee copies register-passed arguments into their parameter slots.
  Argument `i >= 6` is loaded from `16 + 8 * (n - 1 - i)(%rbp)`.
  Closure calls pass the closure pointer as argument 0 in `%rdi`.
- A result returns in `%rax`; `f64` returns in `%xmm0`. Unit results zero
  `%rax` (or `%xmm0`). `Unreachable` terminates with `ud2`.
- Runtime helpers (`vice_*`, `vtype_t*`, lambda helpers) use the System V
  AMD64 integer argument registers (`%rdi`, `%rsi`, `%rdx`, `%rcx`, `%r8`,
  `%r9`), `%rax` for integer results and `%xmm0` for floating-point results.
  They follow libc ABI expectations for stack alignment and callee-saved
  registers.

## Managed value layouts

A managed value is a pointer to a heap object. The first 16 bytes are a
header shared by all managed objects: offset 0 is the reference count and
offset 8 is a pointer to the type operations table. Payload fields begin at
offset 16. The operations table has six function words in this order:
`dup`, `drop`, `clone`, `eq`, `payload_drop`, `singleton`.

| Value | Payload layout |
|---|---|
| `String` | length at +16; bytes at +24 followed by a NUL byte; allocation size 25 + length |
| `[T; n]` | length at +16; elements at +24 + 8*i; allocation size 24 + 8*n |
| `Vec<T>` | length at +16, capacity at +24, data pointer at +32, element operations pointer at +40; object size 48 |
| `Map<K, V>` | length at +16, entry capacity at +24, entries pointer at +32, key operations pointer at +40, value operations pointer at +48, hash function pointer at +56, bucket pointer at +64, bucket capacity at +72; object size 80; entries are 16-byte key/value pairs in insertion order and buckets hold 1-based entry indices |
| Struct | fields at +16 + 8*i |
| Enum | tagged form: tag at +16, payload fields at +24 + 8*i; tagless two-variant enums with one unit variant omit the tag, store payload fields at +16, and represent the unit variant by a static singleton pointer |
| Closure | header followed by captured words; the closure parameter occupies slot 0 and capture i loads from 24 + 8*i |

Small objects up to 256 bytes use the runtime free lists and a bump pool;
larger objects use libc allocation. The runtime frees returned pool blocks
through the same size-class free lists. Scalar values (`i64`, `bool`,
`()`) stay in slots; `f64` is stored in slots and moved through `%xmm0`.
Two-variant tagless layouts are detected by pointer comparison with the
static unit singleton, so constructors, patterns and type helpers must
agree on that representation.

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
  transfers back to the caller.
- `Drop` releases a live reference and clears its slot. `Dup` increments the
  reference count and defines a second owned slot. `Mov` of an owned value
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
