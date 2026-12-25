# Vice language reference

The [grammar](grammar.ebnf) lists tokens, precedence and productions.
See [diagnostics](errors.md) for error codes and [bundled libraries](../stdlib/index.md)
for APIs that require imports. Each program below can run with `vice run file.vc`.

## Programs and modules

A program starts in `fn main()` in the entry file. Import individual names
with `use util::clamp;` or a group with `use util::{clamp, Pair};`.
Call `clamp(...)` by its imported name. See [the complete example](../../examples/v02_syntax.vc)
and [its sibling module](../../examples/util.vc).

- The loader searches for `util.vc` beside the entry file, even for imports
  inside other modules. It then tries the directory named by `VICE_LIBS`,
  which defaults to `$HOME/.vice/libs`.
- Imports must be acyclic. A module exports its own functions, structs,
  enums and traits. Imported names stay local to the importing module.
  Stage1 accepts `pub` without enforcing visibility.
- Imported names cannot collide with each other or local declarations.
  Builtins are available without imports. Use free functions such as
  `push(v, x)`. The dot selects a field.

Without a file argument, `check`, `run`, `build` and `test` use the entry
from `vice.toml` in the working directory, defaulting to `src/main.vc`. A manifest requires a name
and a three-part version. The package keys can also appear under `[package]`.

```toml
name = "sample"
version = "0.1.0"
entry = "src/main.vc"

[deps]
math = "0.1.0"
```

With a valid manifest, list each library dependency under `[deps]`.
Only names matter. The loader checks that each declared library exists
even when unused. Local sibling modules need no declaration. An explicit
file argument still triggers dependency checks if the loader finds a
valid manifest in the file’s directory or along its parent path (up to
eight directories including the starting directory).

Use `vice doc [--json]` to list the declarations, signatures and declared
types of the loaded modules without checking function bodies. See the
[CLI guide](../cli.md) for the output shape.

## What gets checked

Stage1 parses the entry file and its transitive imports. It registers names,
checks concrete struct and enum fields, and validates trait implementations
across the loaded program. Function checking starts at different roots.

- `vice check`, `vice build` and `vice run` start at `main`. Checking alone
  never executes the program.
- `vice test` starts at non-generic `test_*` functions in the loaded modules.
  Each must take no arguments and return unit. Tests can run without `main`.

Stage1 follows calls and checks generic functions at the concrete types
used. By default, an unused function can have an unresolved signature or an
ill-typed body and still pass. Syntax errors in that function still fail
parsing. To check a library function, call it from an entry point or a test.
See the [unused generic fixture](../../tests/language/pass/v04_dead_generic_unchecked.vc).

`vice check --all` reaches every non-generic function body in the loaded
modules, including functions unreachable from `main` or the test roots.
Generic functions are still checked only at the concrete types used, so an
unused generic body can remain unchecked. Add `--deny-warnings` to fail the
command when it reports a warning.

## Functions and bindings

```vice
fn sum(values: [i64; 3]) -> i64 {
    var total = 0;
    var i = 0;
    while (i < len(values)) {
        total = total + values[i];
        i = i + 1;
    }
    return total;
}

fn main() {
    let values = [2, 3, 5];
    print(sum(values));
}
```

Parameters require types. Omitting the return type means unit (`()`).
Use `return;` or fall through for unit. A function returning a value must
return it explicitly on every path or terminate the process.

A binding takes its type from its initializer unless annotated.
`let` and parameters are immutable unless declared `inout`. Use `var` for
reassignment or mutation. A block introduces a scope. An inner binding can
shadow an outer one.

Parameters may declare a transfer effect before the name:

- `borrow name: T` borrows the caller's value for the call without transferring
  ownership. The callee may read or borrow it, but moving or retaining the
  borrowed value (returning, storing, capturing or passing it to a consuming
  parameter) reports `E0205`.
- `own name: T` states the ordinary consuming transfer explicitly. The callee
  owns the argument and the caller's value remains valid under value semantics.
- `inout name: T` makes the parameter binding mutable and writes its final value
  back to the caller's mutable variable argument. The argument must be a mutable
  variable; other arguments and immutable bindings report `E0205`. Early
  returns, multiple `inout` parameters and non-unit return values are supported.

Parameter effects are not allowed on closure parameters (`E0114`).

Trailing parameters may have literal defaults. At a call site, arguments may
be named after the first positional argument; named arguments must remain in
parameter order so evaluation order stays unchanged. Missing trailing
parameters use their defaults.

```vice
fn rectangle(width: i64, height: i64 = 1, label: String = "box") -> String {
    return label + ":" + to_string(width * height);
}

fn main() {
    print(rectangle(4));
    print(rectangle(4, label: "tile"));
}
```

Conditions in `if`, `else if` and `while` require parentheses and a `bool`.
Bodies use braces. Loops over integer ranges and collections use `for`:

```vice
fn main() {
    let values = [1, 2, 3];
    var map: Map<i64, i64> = Map::new();
    insert(map, 1, 10);
    for i in 0..3 { print(i); }
    for value in values { print(value); }
    for (key, value) in map { print(key + value); }
}
```

Ranges and collections are evaluated once. Loop bindings are immutable and
the loop body introduces a scope. Ranges use an exclusive end. Iteration over
a `Map` follows its entry order; two bindings bind each key and value.

A deferred call runs when its enclosing scope exits, including on `return`
and `?` propagation. Deferred calls run in reverse declaration order and must
return `()` and use immutable bindings:

```vice
fn main() {
    defer print("finished");
    print("body");
}
```

Bindings, assignments, expression statements, `defer`, and returns end with a
semicolon. `if`, `while`, `for` and `match` are statements.

## Scalars and operators

Vice has no implicit numeric conversions. Binary operators group to the
left at each precedence level. From highest to lowest, the levels are
postfix access and `?`, unary `-` and `!`, multiplication and division
(including `%`), addition and subtraction, ordering, equality, `&&`, then `||`.

- `i64` is a signed 64-bit integer. Decimal literals range from 0 to
  9223372036854775807. Unary negation, addition, subtraction and multiplication
  wrap. Division truncates toward zero. Both `/` and `%` abort with `E0601`
  for a zero divisor or the minimum integer and divisor `-1`.
- `f64` uses double precision. Write literals such as `1.25`. Division by
  zero produces infinity or NaN. Remainder requires integers.
- `bool` has the values `true` and `false`. `!` negates a boolean.
  `&&` and `||` short-circuit.
- Numbers and strings support `<`, `<=`, `>` and `>=`. Equality (`==`, `!=`)
  compares values of the same type. Aggregate equality compares contents
  and can take time proportional to their size. Function values do not
  support equality.

## Structs, enums and matching

```vice
struct Point {
    x: i64,
    y: i64,
}

enum Shape {
    Rect(Point),
    Empty,
}

fn area(shape: Shape) -> i64 {
    match (shape) {
        Shape::Rect(p) => { return p.x * p.y; }
        Shape::Empty => { return 0; }
    }
}

fn main() {
    var size = Point { x: 2, y: 3 };
    size.x = 4;
    print(area(Shape::Rect(size)));
}
```

A struct literal supplies each named field exactly once. An enum variant
has zero or more positional fields. Qualify variants with the enum name,
including in patterns. The first matching arm runs. A bare name binds the
matched value within the arm, `_` discards it and a literal tests equality.
Variant payloads can contain nested patterns.

Cover every case. Include both boolean values or every enum variant and
its payloads. For numbers and strings, include a binding or wildcard.
Stage1 checks each payload position independently and can miss uncovered
combinations. Include a fallback arm when matching several fields by
literal or variant.

## Option and Result

`Option<T>` represents a present value (`Option::Some(x)`) or absence
(`Option::None`). `Result<T, E>` represents success (`Result::Ok(x)`)
or failure (`Result::Err(e)`). Postfix `?` unwraps `Result` success or
`Option` presence. On `Result::Err` or `Option::None`, it returns the same
variant from the enclosing function. Result error types must match exactly.
Use `match` when you need a custom fallback.

```vice
fn parse(s: String) -> Result<i64, String> {
    match (to_i64(s)) {
        Option::Some(n) => { return Result::Ok(n); }
        Option::None => { return Result::Err("expected an integer"); }
    }
}

fn twice(s: String) -> Result<i64, String> {
    let n = parse(s)?;
    return Result::Ok(2 * n);
}

fn half(n: i64) -> Option<i64> {
    if (n % 2 == 0) { return Option::Some(n / 2); }
    return Option::None;
}

fn quarter(n: i64) -> Option<i64> {
    let value = half(n)?;
    return Option::Some(value / 2);
}

fn main() {
    match (twice("21")) {
        Result::Ok(n) => { print(n); }
        Result::Err(message) => { eprint(message); }
    }
    match (quarter(8)) {
        Option::Some(n) => { print(n); }
        Option::None => { print("none"); }
    }
}
```

## Generics and traits

Functions, structs and enums can declare type parameters, as in
`fn id<T>(x: T) -> T`, `struct Box<T> { value: T }` and
`enum Maybe<T> { Some(T), None }`. Calls infer type arguments from
arguments and the expected result. Supply a binding or return type
when inference lacks information. Stage1 generates concrete instances
subject to [instantiation limits](errors.md#instantiation-limits).

```vice
trait Show {
    fn show(x: Self) -> String;
}

impl Show for i64 {
    fn show(x: i64) -> String {
        return to_string(x);
    }
}

fn render<T: Show>(x: T) -> String {
    return Show::show(x);
}

fn main() {
    print(render(42));
}
```

The first parameter of each trait method has type `Self`. Each concrete
implementation must supply all methods with matching signatures.
`Show::show(x)` selects the unique implementation for the type of `x`
at compile time. Combine bounds with `+`. Implementations and their
methods cannot declare generic parameters.

## Values, closures and mutation

Assignment and argument passing copy values. The original remains usable.
The runtime can share storage and copy on write. Changes affect only the
mutated binding. Closures capture an immutable snapshot when created.
A function type such as `fn (i64) -> i64` can describe a parameter, a local
or a return value. Bind a returned closure to a name before calling it.

```vice
fn main() {
    var a: Vec<i64> = Vec::new();
    push(a, 1);
    let b = a;
    let size = fn () -> i64 { return len(a); };
    push(a, 2);
    assert_eq(len(a), 2, "updated vector");
    assert_eq(len(b), 1, "original copy");
    assert_eq(size(), 1, "captured copy");
}
```

## Collection builtins

`len(x)` returns an `i64` and `is_empty(x)` returns a `bool` for arrays,
vectors, maps and strings. Indices are zero-based `i64` values. Array
and vector indexing outside `0 <= i < len(x)` aborts with `E0701`.
Assigning to a field or index requires a `var` root. Mutating builtins
require a mutable variable as their first argument.

- `[T; N]` is a fixed array. Write `[1, 2, 3]` or repeat a value with
  `[0; 3]`. Lengths and repeat counts are integer literals.
- Create a `Vec<T>` with `Vec::new()` or `Vec::with_capacity(n)`.
  Negative capacity triggers `E0704`. `get(v, i)` returns `Option<T>`
  with `None` out of range. `push(v, x)` appends. `pop(v)` removes the
  last element and returns `Option<T>` with `None` for an empty vector.
  `set(v, i, x)` replaces an element with the same checks as `v[i] = x;`.
- Create a `Map<K, V>` with `Map::new()`. Keys must be `i64` or `String`.
  `insert(m, k, v)` adds or replaces an entry. `contains_key(m, k)`
  returns a boolean. `get(m, k)` and `remove(m, k)` return `Option<V>`
  with `None` for an absent key. Only `remove` deletes the entry.
  Map equality is sensitive to entry order.
- `clear(x)` empties a vector or map.

## String builtins

`String` is immutable. Use `+` to concatenate and `join(parts, separator)`
to combine a `Vec<String>` with a string separator. Comparisons use
lexicographic byte order. For UTF-8 text, byte counts can differ from
character counts.

String literals support escapes and `{expression}` interpolation. An
interpolation expression is converted with `to_string`. Write `{{` and `}}`
for literal braces. A braced segment is interpolated only when it parses as
exactly one expression; otherwise its braces remain literal. Prefix a string
with `r` to disable escapes and interpolation, and use triple quotes for a
multiline string:

```vice
fn main() {
    let name = "Vice";
    let message = "Hello, {name}!";
    let path = r"C:\tmp\file";
    let body = """
line one
line two
""";
    print(message);
    print(path);
    print(body);
}
```

- `len(s)` counts bytes. `byte_at(s, i)` returns an `i64` from 0 to 255
  or aborts with `E0701`. Strings have no indexing syntax.
- `slice(s, start, end)` includes the start byte and excludes the end.
  Invalid bounds or splitting a UTF-8 code point triggers `E0702`.
- `from_byte(n)` creates a one-byte string. Values outside 0 through
  255 trigger `E0704`. A single byte above 127 is incomplete UTF-8.
- `to_i64(s)` and `to_f64(s)` return `Option<i64>` and `Option<f64>`
  respectively. A failed parse gives `None`. `to_string(x)` accepts
  integers, floats, booleans and strings.

## I/O, process and test builtins

| Call | Behavior |
|---|---|
| `print(x)`, `eprint(x)` | Write a scalar or string followed by a newline to stdout or stderr respectively. Floats use `%.15g` and booleans use `true` or `false`. |
| `write_stdout(text)` | Write a string without adding a newline. |
| `read_line()` | Read stdin into `Option<String>`, stripping the line ending. EOF gives `None`. |
| `file_exists(path)` | Test a string path and return a boolean. |
| `read_file(path)` | Return the contents as `Result<String, String>`. |
| `write_file(path, contents)`, `remove_file(path)` | Write a string or delete a file. Both return `Result<(), String>`. |
| `args()` | Return `Vec<String>` including the executable name at index zero. |
| `get_env(name)` | Look up an environment variable as `Option<String>`. |
| `run_process(program, arguments)` | Run a program directly with a `Vec<String>`. Returns `Result<RunResult, String>`. A completed process has an `i64` field `code` and string fields `stdout` and `stderr`. |
| `time_now_ms()`, `sleep_ms(n)` | Read Unix time in milliseconds or sleep for a duration in milliseconds. Both use `i64` for milliseconds. |
| `tty_enter_raw()`, `tty_restore()` | Save and switch stdin to raw terminal mode when both stdin and stdout are terminals, or restore it. Restoring also resets attributes, shows the cursor and leaves the alternate screen; a saved state is restored by an exit handler on normal exit, `exit`/`exit_now` or runtime abort, but not on fatal signals. `tty_enter_raw` returns a boolean. |
| `read_byte(timeout_ms)` | Read one byte from stdin without buffering. Nonnegative timeouts wait that many milliseconds; negative timeouts wait indefinitely. Returns `0..255`, `-1` on timeout, `-2` on EOF and `-3` on read/poll error. |
| `flush_stdout()` | Flush buffered standard output, returning unit. |
| `term_cols()`, `term_rows()` | Query the terminal size with `TIOCGWINSZ`, falling back to 80 columns and 24 rows. Both return `i64`. |
| `net_tcp_listen(host, port)`, `net_tcp_connect(host, port)` | Open a TCP listener or connection using system IPv4/IPv6/DNS resolution. Ports are `0..65535`; an empty `host` binds all interfaces. Both return `Result<i64, String>` with the socket descriptor. |
| `net_tcp_accept(listener)` | Wait for one incoming TCP connection and return `Result<i64, String>` with the descriptor. |
| `net_tcp_read(stream, max_bytes)` | Read up to `max_bytes` (clamped to 1 MiB) and return `Result<String, String>`; an empty string reports EOF. |
| `net_tcp_write(stream, data)` | Send every byte of `data` without raising `SIGPIPE` and return `Result<i64, String>` with the count written. |
| `net_tcp_close(stream)`, `net_tcp_port(stream)` | Close a descriptor, returning unit, or return its local bound port as `i64` (`-1` on error). |
| `net_udp_bind(host, port)`, `net_udp_connect(host, port)` | Open a bound or connected UDP socket using IPv4/IPv6/DNS resolution and return `Result<i64, String>`. |
| `net_udp_send(stream, data)`, `net_udp_recv(stream, max_bytes)` | Exchange one datagram on a connected UDP socket, returning `Result<i64, String>` or `Result<String, String>`. |
| `net_udp_send_to(stream, host, port, data)`, `net_udp_recv_from(stream, max_bytes)` | Send a datagram to a resolved peer or receive one while recording the sender address. |
| `net_udp_peer(stream)`, `net_udp_peer_port(stream)` | Return the numeric sender host (empty when unknown) and port (`-1` when unknown) from the most recent `net_udp_recv_from` on that descriptor. |
| `net_resolve(host)` | Resolve a hostname or numeric address to newline-separated numeric IPv4/IPv6 addresses as `Result<String, String>`; an empty host is an error. |
| `bytes_slice(s, start, end)` | Copy a byte range without UTF-8 boundary checks; invalid bounds trigger `E0702`. |
| `net_poll_readable(stream, timeout_ms)` | Poll one descriptor for read readiness: returns `1` ready, `0` timeout, `-1` error; negative timeouts wait forever. |
| `net_random_bytes(count)` | Return `count` random bytes from `getrandom` as `Result<String, String>`; negative counts fail. |
| `exit(code)`, `exit_now(code)` | Terminate with the given integer status. Both count as terminating control flow. |
| `assert(condition, message)`, `assert_eq(a, b, message)` | Abort with `E0703` and a string message on a false condition or unequal values. |
| `todo(reason)` | Typecheck as any type and report a warning with the reason during `vice check`. `vice build`, `vice run` and `vice test` reject a hole with `E0413`. |
