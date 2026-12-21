# Bundled standard library

Vice ships twelve source modules. Choose [string](#string), [convert](#convert)
and [io](#io) for text, [collections](#collections) for data structures,
[math](#math) and [random](#random) for numbers, [path](#path), [fs](#fs),
[time](#time) and [os](#os) for system tasks, [net](#net) for TCP networking,
or [tui](#tui) for interactive terminal applications. For builtins such as `len`,
`push` and `print`, see the [language reference](../language/reference.md).

## Imports and dependencies

Import names with `use` before the first declaration. A standalone file
outside a project needs only the imports. Save any example as `main.vc`
and run `vice run main.vc`. From a built checkout, use
`VICE_LIBS="$PWD/libs" build/vice run main.vc`.

In a project, also list each required module under `[deps]` in `vice.toml`.
For the first example, append this section to the manifest.

```toml
[deps]
string = "0.1.0"
convert = "0.1.0"
io = "0.1.0"
```

Vice reads the names only. It also accepts a bare name per line as in the
[demo manifest](../../examples/stdlib_demo/vice.toml). It neither downloads
packages nor checks versions.

- The loader looks beside the entry file first. A local `string.vc` takes
  precedence over the bundled module.
- For library lookup, a nonempty `VICE_LIBS` replaces `$HOME/.vice/libs`.
  A manifest project must declare any import that needs library lookup
  (`E0124`). Each declared dependency must have a readable `<name>.vc`
  there, even when unused or shadowed (`E0125`).
- Modules have no private visibility marker. Helpers such as `find_from`
  and `floor_pos` are importable. This guide covers the intended operations.
  Consult the linked source for implementation helpers that can change.

## string

[Source](../../libs/string.vc) · All arguments are `String`.

| Call | Returns | Behavior |
| --- | --- | --- |
| `trim(s)` | `String` | Removes spaces, tabs, LF and CR at both ends. |
| `split(s, sep)` | `Vec<String>` | Keeps empty fields, including trailing ones. An empty separator produces one field containing all of `s`. |
| `replace(s, from, to)` | `String` | Replaces all non-overlapping matches left to right. Empty `from` leaves `s` unchanged. |
| `contains(s, needle)` | `bool` | Tests for an exact substring. An empty needle always matches. |

`contains`, `split` and `replace` search byte offsets without slicing inside
a code point, so multibyte UTF-8 text is searched safely at byte boundaries.
`trim` only advances past ASCII whitespace. Returned splits and replacements
preserve the original bytes around matched separators.

```vice
use string::{split, trim};
use convert::{parseInt, toString};
use io::{println};

fn main() {
    let fields = split("count, 42", ",");
    match (parseInt(trim(fields[1]))) {
        Option::Some(n) => { println(fields[0] + "=" + toString(n)); }
        Option::None => { println("invalid count"); }
    }
}
```

## convert

[Source](../../libs/convert.vc) · Both parsers require the entire string to
parse and return `Option::None` on invalid input or a reported range error.
Trim whitespace first.

- `parseInt(s: String) -> Option<i64>` accepts signed or unsigned decimal text.
- `parseFloat(s: String) -> Option<f64>` accepts fractions and exponents.
  The first byte must be a digit, sign or dot. The runtime uses `strtod`,
  so the accepted forms include hexadecimal floats and signed infinities.
- `toString<T: Text>(x: T) -> String` calls `Text::text(x)`. The module
  supplies implementations for `i64`, `f64`, `bool` and `String`. Strings
  pass through unchanged.

## io

[Source](../../libs/io.vc) · Importing `print` from `io` selects the
string-only writer in place of the builtin.

- `print(text: String)` writes to standard output without a newline.
  `println(text: String)` adds LF. Both return unit.
- `readLine() -> Option<String>` reads up to 4095 bytes from standard input,
  stopping after LF. It strips a final LF and then a final CR. Longer lines
  continue on the next call. A blank line gives `Some("")`. End of input
  or a read error gives `None`. Embedded NUL truncates the returned text.

## collections

[Source](../../libs/collections.vc) · Updates return the new collection.
Assign it back to keep the change. Earlier copies retain their values.
Every length returns `i64`. A missing lookup or empty peek returns
`Option::None`. Popping an empty collection or removing an absent key
leaves the contents unchanged.

| Type | Constructors | Updates | Queries |
| --- | --- | --- | --- |
| `List<T>` | `list_new()`, `list_from(items)` | `list_push(l, x)` appends | `list_len(l)`, `list_get(l, i) -> Option<T>` at zero-based `i64` index, `list_contains(l, x) -> bool` |
| `Stack<T>` | `stack_new()`, `stack_from(items)` | `stack_push(s, x)` appends, `stack_pop(s)` removes last | `stack_len(s)`, `stack_peek(s) -> Option<T>` reads last |
| `Queue<T>` | `queue_new()`, `queue_from(items)` | `queue_push(q, x)` appends, `queue_pop(q)` copies all but the first element | `queue_len(q)`, `queue_peek(q) -> Option<T>` reads first |
| `Set<T>` | `set_new()` | `set_add(s, x)` ignores duplicates, `set_remove(s, x)` | `set_len(s)`, `set_contains(s, x) -> bool` |
| `Map` | `map_new()` | `map_set(m, k, v)` inserts or replaces, `map_remove(m, k)` | `map_len(m)`, `map_get(m, k) -> Option<String>`, `map_contains(m, k) -> bool` |

The `_from` constructors take a `Vec<T>` in order. Element arguments
`x` have type `T`. List membership and set membership, insertion and removal
scan linearly and require `T: KeyEq`. The library defines
`KeyEq::key_eq(a, b) -> bool` for `i64`, `String` and `bool`.
The module's `Map` wraps a builtin `Map<String, String>`, so both `k` and
`v` are strings.

```vice
use collections::{Queue, queue_new, queue_push, queue_pop, queue_peek, queue_len};

fn main() {
    var q: Queue<String> = queue_new();
    q = queue_push(q, "first");
    q = queue_push(q, "second");
    let original = q;
    q = queue_pop(q);
    assert_eq(queue_len(original), 2, "original queue");
    match (queue_peek(q)) {
        Option::Some(x) => { assert_eq(x, "second", "front"); }
        Option::None => { assert(false, "expected an item"); }
    }
}
```

## math

[Source](../../libs/math.vc) · All arguments and results are `f64`.
Use moderate finite inputs and allow for rounding. These routines provide
no error bounds or checked error results.

| Call | Behavior and limits |
| --- | --- |
| `abs(x)`, `floor(x)` | Absolute value and rounding toward negative infinity. |
| `sqrt(x)` | Negative inputs give NaN. Converges to the rounded result for finite positive inputs, including very large and very small values; positive infinity returns infinity. |
| `ln(x)`, `exp(x)` | Natural logarithm and exponential. Nonpositive log inputs give NaN; logarithm of positive infinity returns infinity. Exponential overflow returns infinity, underflow returns zero, and infinite/NaN inputs return the corresponding infinity/NaN. |
| `pow(x, y)` | Integer exponents use repeated squaring. Negative bases with fractional exponents give NaN; infinite exponents follow the magnitude of the base, with an undefined `-1` base giving NaN. A zero exponent gives 1 even for zero base; zero to a negative exponent gives positive infinity. |
| `sin(x)`, `cos(x)` | Angles in radians. Range reduction is finite for large angles but loses precision for huge magnitudes; infinities give NaN. |

## random

[Source](../../libs/random.vc) · Deterministic pseudorandom values for
reproducible runs. Modulo reduction can bias results. Keep the state in the
caller and advance it explicitly between draws.

- `seed(s: i64) -> i64` initializes state. Zero selects a fixed default.
  `next(state: i64) -> i64` advances the sequence.
- `int(state: i64, lo: i64, hi: i64) -> i64` maps the state to
  `[lo, hi)`. If `hi <= lo` it returns `lo`. Keep the positive span within
  `i64` range.
- `float(state: i64) -> f64` maps the state to one of a million steps
  from zero through 0.999999.
- `shuffle<T>(v: Vec<T>, state: i64) -> Vec<T>` returns a permutation
  using a local copy of the state.

```vice
use random::{seed, next, float};
use math::{sqrt};

fn main() {
    var state = seed(42);
    let x = float(state);
    state = next(state);
    let y = float(state);
    let distance = sqrt(x * x + y * y);
    assert(distance >= 0.0 && distance < 1.415, "unit square");
    print(distance);
}
```

## path

[Source](../../libs/path.vc) · All arguments and results are `String`.
These operations treat `/` as the separator and never consult the filesystem
or follow symbolic links.

- `join(a, b)` inserts a slash if needed. An absolute `b` replaces `a`.
  An empty argument gives the other path.
- `extension(p)` returns the suffix after the last dot in the final component.
  A lone leading dot, a trailing dot or no dot gives `""`.
- `normalize(p)` removes redundant separators and `.`, collapses `..`
  against preceding ordinary components and preserves unmatched `..` only
  in relative paths. Empty results become `.` or `/`.
- `resolve(base, p)` normalizes the joined path. An absolute `p` ignores
  the base.

## fs

[Source](../../libs/fs.vc) · Match `Result::Ok` or `Result::Err(message)`
on file operations. Error messages are strings.

- `read(path: String) -> Result<String, String>` reads a whole seekable file.
- `write(path: String, contents: String) -> Result<(), String>` creates
  or truncates the file.
- `delete(path: String) -> Result<(), String>` removes the named entry.
  It can also remove an empty directory.
- `exists(path: String) -> bool` checks existence, including directories.
  A failed check also returns false. Handle errors on the actual operation.

```vice
use path::{resolve};
use fs::{read};
use os::{platform};
use time::{format};

fn main() {
    print(platform());
    print(format(0));
    match (read(resolve(".", "vice.toml"))) {
        Result::Ok(s) => { print(len(s)); }
        Result::Err(_) => { print("No readable manifest here"); }
    }
}
```

## time

[Source](../../libs/time.vc) · Both clocks use Unix wall time, which can
move backwards.

- `now() -> i64` returns milliseconds. `timestamp() -> i64` returns whole seconds.
- `format(epoch_seconds: i64) -> String` formats seconds in UTC.
  Zero and negative inputs give `1970-01-01 00:00:00`.
- `sleep(ms: i64)` requests a delay in milliseconds and returns unit.
  Nonpositive delays do nothing. Interruptions can end the wait early.

## os

[Source](../../libs/os.vc)

- `getenv(name: String) -> Option<String>` returns `None` for an unset variable.
- `exit(code: i64)` terminates the process with the supplied status.
- `platform() -> String` always returns `"linux"`.


## net

[Source](../../libs/net.vc) · Foundational networking primitives: raw `i64`
TCP and UDP socket descriptors from the native runtime, hostname resolution,
URL and query helpers, Base64/SHA-1 utilities, plain HTTP/1.1, Server-Sent
Events and RFC 6455 WebSocket codecs. Host strings use the platform resolver,
so IPv4 addresses, IPv6 addresses and DNS names work for both listening and
connecting. Ports are `0..65535`; port `0` in `tcp_listen` or `udp_bind` asks
the kernel for an ephemeral port, which `tcp_port`/`udp_port` report.

| Call | Behavior |
| --- | --- |
| `tcp_listen(host, port) -> Result<i64, String>` | Create a listening socket. An empty `host` binds every interface; `SO_REUSEADDR` is set. |
| `tcp_connect(host, port) -> Result<i64, String>` | Connect to a TCP peer, trying each resolved address in order. |
| `tcp_accept(listener) -> Result<i64, String>` | Wait for one connection; retries interrupted waits. |
| `tcp_read(stream, max_bytes) -> Result<String, String>` | Read up to `max_bytes` bytes (clamped to 1 MiB; nonpositive sizes return an empty string). An empty string also reports EOF; errors return `Err` with the OS message. |
| `tcp_write(stream, data) -> Result<i64, String>` | Send all bytes and return the count. Writes suppress `SIGPIPE`. |
| `tcp_close(stream)` | Close the descriptor, returning unit. |
| `tcp_port(stream) -> i64` | Local bound port, or `-1` if the descriptor is invalid. |

### UDP

| Call | Behavior |
| --- | --- |
| `udp_bind(host, port) -> Result<i64, String>` | Create a bound UDP socket. An empty `host` binds every interface; `SO_REUSEADDR` is set. |
| `udp_connect(host, port) -> Result<i64, String>` | Create a connected UDP socket; `udp_send` and `udp_recv` exchange datagrams with that peer. |
| `udp_send(stream, data) -> Result<i64, String>` | Send one datagram on a connected UDP socket without raising `SIGPIPE`; returns the byte count. |
| `udp_recv(stream, max_bytes) -> Result<String, String>` | Receive one datagram, truncated to `max_bytes` (clamped to 64 KiB). Nonpositive sizes return an empty string without reading. |
| `udp_send_to(stream, host, port, data) -> Result<i64, String>` | Send one datagram to the resolved host and port. |
| `udp_recv_from(stream, max_bytes) -> Result<String, String>` | Receive one datagram and record its sender. |
| `udp_peer(stream) -> String` | Numeric sender address recorded by the most recent `udp_recv_from`, or `""` if it was for another descriptor. |
| `udp_peer_port(stream) -> i64` | Sender port for the most recent `udp_recv_from`, or `-1`. |
| `udp_port(stream) -> i64` | Local bound port, or `-1` if the descriptor is invalid. |
| `udp_close(stream)` | Close the descriptor, returning unit. |

### DNS

| Call | Behavior |
| --- | --- |
| `resolve(host) -> Result<Vec<String>, String>` | Resolve a hostname or numeric address to numeric IPv4/IPv6 address strings using the system resolver. |
| `resolve_first(host) -> Result<String, String>` | First address from `resolve`, or `Err` when there are none. |
| `split_lines(text) -> Vec<String>` | Split newline-separated text; helper used by `resolve`. |

Descriptors are plain `i64` values without lifetime tracking; close each one
once and do not reuse it afterwards. UDP sender metadata is tracked for the
most recent `udp_recv_from` descriptor only. Timeouts use `wait_readable` (a
level-triggered `poll` readiness check). HTTP support is plain HTTP/1.1 only;
TLS/HTTPS, HTTP/2, nonblocking sockets and WebSocket extensions are not
implemented. In a project manifest add `net = "0.1.0"` to `[deps]`.

```vice
use net::{tcp_listen, tcp_port, tcp_connect, tcp_accept, tcp_write, tcp_read, tcp_close};

fn ping() -> Result<String, String> {
    let listener = tcp_listen("127.0.0.1", 0)?;
    let client = tcp_connect("127.0.0.1", tcp_port(listener))?;
    let server = tcp_accept(listener)?;
    tcp_write(client, "ping")?;
    let reply = tcp_read(server, 16)?;
    tcp_close(client);
    tcp_close(server);
    tcp_close(listener);
    return Result::Ok(reply);
}

fn main() {
    match (ping()) {
        Result::Ok(reply) => { print("echo: " + reply); }
        Result::Err(e) => { print("failed: " + e); }
    }
}
```

```vice
use net::{udp_bind, udp_port, udp_send_to, udp_recv, udp_recv_from, udp_peer, udp_peer_port, udp_close, resolve_first};

fn echo_udp() -> Result<String, String> {
    let server = udp_bind("127.0.0.1", 0)?;
    let client = udp_bind("127.0.0.1", 0)?;
    udp_send_to(client, "127.0.0.1", udp_port(server), "ping")?;
    let request = udp_recv_from(server, 64)?;
    let host = resolve_first("127.0.0.1")?;
    assert_eq(host, "127.0.0.1", "dns");
    udp_send_to(server, udp_peer(server), udp_peer_port(server), request)?;
    let reply = udp_recv(client, 64)?;
    udp_close(client);
    udp_close(server);
    return Result::Ok(reply);
}

fn main() {
    match (echo_udp()) {
        Result::Ok(reply) => { print("udp echo: " + reply); }
        Result::Err(e) => { print("failed: " + e); }
    }
}
```


### Utilities and encoding

| Call | Behavior |
| --- | --- |
| `wait_readable(stream, timeout_ms) -> i64` | Poll one descriptor for read readiness: `1` ready, `0` timeout, `-1` error. Negative timeouts wait forever. |
| `random_bytes(count) -> Result<String, String>` | Return `count` cryptographically secure bytes from `getrandom`; negative counts fail. |
| `base64_encode(data) -> String`, `base64_decode(data) -> Result<String, String>` | Standard Base64 with padding; decoding ignores ASCII whitespace and rejects invalid input. |
| `sha1_bytes(input) -> String`, `sha1_hex(input) -> String` | Raw 20-byte SHA-1 digest or lowercase hexadecimal digest. |
| `url_encode(s) -> String`, `url_decode(s) -> String`, `url_decode_form(s) -> String` | Percent-encode unreserved-safe bytes or decode `%XX`; the form variant also maps `+` to space. |
| `parse_query(query) -> Vec<QueryParam>`, `format_query(params) -> String` | Decode/encode query pairs (`%XX` and `+`); `QueryParam` has `name` and `value`. |
| `parse_url(raw) -> Result<Url, String>` | Parse an absolute URL into `Url` (`scheme`, `host`, `port`, `path`, `query`, `fragment`), including bracketed IPv6 hosts and default ports. |
| `url_target(url) -> String`, `url_hostport(url) -> String` | HTTP request target (`path` plus query) and host header value. |

`bytes_slice(s, start, end)` is the binary-safe counterpart of `slice`; it does
not enforce UTF-8 boundaries and is used for HTTP bodies and WebSocket payloads.

### HTTP/1.1

`HttpHeader { name, value }`, `HttpRequest { method, target, version, headers, body }`
and `HttpResponse { version, status, reason, headers, body }` are value structs.

| Call | Behavior |
| --- | --- |
| `http_header_add(headers, name, value)`, `http_header_set(headers, name, value)` | Return headers with a value appended or replaced (case-insensitive names). |
| `http_header_get(headers, name) -> Option<String>`, `http_header_has(headers, name)`, `http_header_contains(headers, name, needle_lower)` | Case-insensitive header lookup and substring check on the lowercased value. |
| `http_build_request(method, target, headers, body) -> String`, `http_build_response(status, reason, headers, body) -> String`, `http_response_text(status, headers, body) -> String` | Serialize messages, adding `Content-Length` when no framing header is present (except 101/204/304 responses). |
| `parse_http_request(raw)`, `parse_http_response(raw)` | Parse a complete raw message, including `Content-Length` and `Transfer-Encoding: chunked` bodies. |
| `http_encode_chunked(body) -> String`, `http_decode_chunked(raw) -> Result<String, String>` | Encode/decode chunked transfer bodies. |
| `http_status_reason(status) -> String` | Standard reason phrase for common status codes. |
| `http_read_request(stream)`, `http_read_response(stream)` | Read one message from a TCP stream using the same framing rules (responses support close-delimited bodies). |
| `http_write_response(stream, status, headers, body) -> Result<i64, String>`, `http_write(stream, text) -> Result<i64, String>` | Send a response or raw text on a stream. |
| `http_client_request(host, port, method, target, headers, body)`, `http_request_url(method, url, headers, body)`, `http_get(url)`, `http_post(url, content_type, body)` | One-shot plain HTTP/1.1 client helpers; `Connection: close` and `Host` are added when absent. Only `http://` URLs are accepted. |

### Server-Sent Events

`SseEvent { event, data, id }`.

| Call | Behavior |
| --- | --- |
| `sse_format(data)`, `sse_format_event(event, data)`, `sse_format_with_id(id, event, data)` | Format one SSE event, splitting multiline data into `data:` lines. |
| `sse_parse(text) -> Vec<SseEvent>` | Parse complete events separated by blank lines; comments and unknown fields are ignored; default event is `message`. |
| `sse_read_event(stream) -> Result<SseEvent, String>` | Read one SSE event from a stream using line-based framing. |

### WebSocket (RFC 6455)

`WsFrame { fin, opcode, masked, payload }`, `WsMessage { opcode, payload }`,
`WsClientHandshake { request, key }`; opcode helpers `ws_opcode_text`,
`ws_opcode_binary`, `ws_opcode_continuation`, `ws_opcode_close`,
`ws_opcode_ping`, `ws_opcode_pong`.

| Call | Behavior |
| --- | --- |
| `ws_accept_key(key) -> String` | Compute `Sec-WebSocket-Accept` from a client key. |
| `ws_handshake_request(host, path) -> Result<WsClientHandshake, String>`, `ws_accept_response(key) -> String`, `ws_is_upgrade(req)`, `ws_request_key(req)`, `ws_accept_handshake(stream, req)` | Build/validate HTTP upgrade requests and responses. |
| `ws_encode_frame(opcode, payload, masked, mask_key)`, `ws_parse_frame(data) -> Result<WsFrame, String>` | Pure frame codec with 7/16/64-bit lengths and masking. A masked frame requires a 4-byte key. |
| `ws_read_frame(stream, expect_masked)`, `ws_write_frame(stream, opcode, payload, masked)` | Stream frame I/O; `expect_masked` is `true` on a server receiving client frames, `false` on a client receiving server frames. |
| `ws_read_message(stream, expect_masked)` | Assemble fragmented messages, reply to ping with pong, ignore pong, and return close frames to the caller. |
| `ws_connect(host, port, path) -> Result<i64, String>` | Client convenience: TCP connect, handshake, verify `Sec-WebSocket-Accept`, return the stream. |

Server frames are unmasked and client frames are masked; extensions and
compression are not negotiated. The [web_chat example](../../examples/web_chat/)
uses these primitives with the HTTP helpers to run a small two-window chat app.


## tui

[Source](../../libs/tui.vc) · A minimal native terminal UI toolkit for agents
and humans. It combines a small screen buffer, a diff renderer and an
Ink-style declarative layout tree: build a `Node` tree each frame, render it
into a `Screen`, then call `screen_draw`. The
[example project](../../examples/tui_demo/) renders a dashboard snapshot
without a terminal.

### Terminal lifecycle

`enter()` switches stdin to raw mode and enters the alternate screen when
stdin and stdout are terminals. It returns `false` without emitting escapes
when either is redirected, so programs can fall back to plain output.
`leave()` restores raw mode, resets attributes, shows the cursor and leaves
the alternate screen. The runtime also restores a saved terminal on normal
exit, `exit`/`exit_now` and runtime aborts; fatal signals and `SIGKILL` do not
run exit handlers. `flush()` flushes buffered stdout.

| Call | Behavior |
|---|---|
| `enter() -> bool` | Enter raw/alternate-screen mode; false if not a terminal. |
| `leave()` | Restore terminal state saved by `enter()`. |
| `flush()` | Flush buffered stdout. |
| `cols()`, `rows() -> i64` | Terminal dimensions, falling back to 80 and 24. |
| `move_to(row, col)`, `clear_screen()` | ANSI cursor/clear helpers with zero-based coordinates; negative coordinates clamp to zero. |
| `hide_cursor()`, `show_cursor()` | Toggle cursor visibility. |
| `set_attr(a)`, `reset_attr()` | Apply a packed style or reset it. |

### Styles

Attrs pack a foreground palette index, background palette index and flags:
`attr(fg, bg, flags)`. `fg` and `bg` are `-1` for the terminal default or
`0..255` for 256-color mode. Invalid indices become default, negative flags
become zero and flags are taken modulo 8. `bold_flag()` is 1,
`underline_flag()` is 2 and `reverse_flag()` is 4. `attr_default()` is the
unstyled value, `attr_ansi(a)` returns the escape sequence,
`attr_fg`/`attr_bg`/`attr_flags` unpack a value, and `attr_ansi(-1)` is reset.

### Input

`read_key(timeout_ms) -> Key` waits for one event. Nonnegative values are
milliseconds; negative values wait indefinitely. It returns `Key::Timeout` on
a timeout, `Key::Eof` at end of input and `Key::Unknown` for read errors or
unrecognized sequences. ASCII and UTF-8 characters become `Key::Char(cp)`,
control bytes 1..26 become `Key::Ctrl(1..26)`, CR/LF become `Enter`, and
tab/backspace keep their names. CSI and SS3 sequences decode arrows,
`Home`, `End`, `PageUp`, `PageDown`, `Delete`, `Insert` and `F(1)` through
`F(12)`; modified sequences return the underlying key. A lone escape is
distinguished from a sequence with a 30 ms follow-up timeout.

`decode_key_bytes(seq) -> Key` is the pure decoder for tests and synthetic
input. Use `key_name(k)` for diagnostics and help text. For responsive apps,
poll with a small timeout (`read_key(50)`) and refresh sizes with `cols()` and
`rows()`; modifier keys, mouse events, bracketed paste and IME composition are
not decoded.

### Screen buffer

Coordinates are zero-based. A `Screen` stores cells as UTF-8 strings with
attrs, plus the previous frame used by the diff renderer. `screen_alloc(r, c)`
creates a fixed-size blank screen and `screen_new()` uses the terminal size.
Updates are value-semantic and return a new `Screen`; assign the result back.
Text controls are sanitized to `U+FFFD`, malformed UTF-8 decodes to `U+FFFD`,
and wide characters occupy a base cell plus an empty continuation cell;
combining marks attach to the previous base cell.

| Call | Behavior |
|---|---|
| `screen_new()`, `screen_alloc(r, c)` | New blank screen using terminal or explicit dimensions. |
| `screen_resize(s)` | Resize to terminal dimensions, preserving the overlapping top-left cells. |
| `screen_clear(s, a)` | Blank all cells with attr `a`; keeps the previous frame so `screen_draw` emits the clears. |
| `screen_invalidate(s)` | Force the next diff to redraw every cell. |
| `screen_put(s, row, col, cp, a)` | Put one code point, including wide cells; `cp` 0 or 32 clears to blank. Out-of-bounds cells are ignored. |
| `screen_text(s, row, col, text, a)` | Draw one clipped line of UTF-8 text; `screen_text_limited` takes an explicit width. |
| `screen_fill(s, row, col, h, w, cp, a)` | Fill a clipped rectangle; zero or negative sizes do nothing. Wide fill characters become `U+FFFD`. |
| `screen_box(s, row, col, h, w, a)` | Draw a single-width light box; 1-cell dimensions draw a line. |
| `screen_line(s, row) -> String` | Plain text of one row for tests and noninteractive snapshots. |
| `screen_diff(s) -> String` | Pure ANSI update from the previous frame. |
| `screen_draw(s) -> Screen` | Emit `screen_diff`, flush when nonempty, and snapshot the current frame. |

### Layout tree

Render declarative trees with `Node` constructors. `row(children, gap)` and
`column(children, gap)` stack children; gaps are clamped to zero.
`Grow(child)` and `Spacer` are flexible and split remaining main-axis space
equally. Fixed children keep their natural size (clipped when space runs out).
Rows stretch children to the row height and columns give children the full
width. `Wrap` breaks words at spaces and splits overlong words at display
width. `Boxed` draws a border and optional title; `pad(child, n)` adds `n`
cells on every side. Build `children` as a `Vec<Node>` with `push`.

| Constructor | Meaning |
|---|---|
| `empty()`, `spacer()` | Nothing, or flexible empty space. |
| `text(s)`, `text_attr(s, a)` | Multiline text clipped to its region; `\n` starts a line. |
| `wrap(s)`, `wrap_attr(s, a)` | Word-wrapped text clipped to its region. |
| `row(children, gap)`, `column(children, gap)` | Horizontal or vertical flex layout. |
| `box(child, title, a)` | Border around a child with an optional title in the top border. |
| `pad(child, n)` | Inset a child by `n` cells. |
| `grow(child)` | Make a child consume an equal share of free main-axis space. |

Use `render(screen, view)` to lay out across the full screen or
`render_area(screen, view, row, col, h, w)` for a region. Widths come from an
approximate `char_width` shared by wrapping, layout and the screen renderer;
`string_width(s)` reports display columns and `utf8_decode(s)` is strict.
Full wcwidth, bidirectional text, grapheme clusters, absolute positioning and
scrollable viewports are not provided. Keep the layout simple and rebuild the
tree when state changes; the diff renderer only sends changed cells.

```vice
use tui::{Node, attr, box, column, grow, render, row, screen_alloc, screen_line, spacer, text, text_attr};
fn main() {
    var header: Vec<Node> = Vec::new();
    push(header, text_attr("Demo", attr(6, -1, 0)));
    push(header, spacer());
    push(header, text("q quit"));
    var panes: Vec<Node> = Vec::new();
    push(panes, grow(box(text("left"), "Left", attr(4, -1, 0))));
    push(panes, grow(box(text("right"), "Right", attr(2, -1, 0))));
    var body: Vec<Node> = Vec::new();
    push(body, row(panes, 1));
    var kids: Vec<Node> = Vec::new();
    push(kids, row(header, 0));
    push(kids, grow(column(body, 0)));
    push(kids, text("Ready."));
    let screen = render(screen_alloc(6, 24), column(kids, 0));
    assert_eq(slice(screen_line(screen, 0), 0, 4), "Demo", "header");
    assert_eq(slice(screen_line(screen, 5), 0, 6), "Ready.", "footer");
}
```

A complete interactive loop keeps the same tree-building shape and polls
input. The example below exits immediately when run without a terminal, so
documentation checks execute it safely.

```vice
use tui::{enter, leave, read_key, screen_draw, screen_new, Key};
fn main() {
    if (!enter()) {
        return;
    }
    var screen = screen_new();
    // Build a frame with screen = render(screen, view) before drawing.
    screen = screen_draw(screen);
    match (read_key(100)) {
        Key::Char(113) => { }
        Key::Timeout => { }
        _ => { }
    }
    leave();
}
```

The terminal helpers are Linux x86-64/POSIX oriented and assume an xterm-like
terminal for escape sequences; capability negotiation, mouse tracking and
signal-driven resize events are intentionally left to later upgrades.
