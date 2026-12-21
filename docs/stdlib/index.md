# Bundled standard library

Vice ships ten source modules. Choose [string](#string), [convert](#convert)
and [io](#io) for text, [collections](#collections) for data structures,
[math](#math) and [random](#random) for numbers, or [path](#path), [fs](#fs),
[time](#time) and [os](#os) for system tasks. For builtins such as `len`,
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
