# Vice — v0.2 Surface Syntax and Platform Decisions

Status: locked for v0.2; extended for v0.4 (generics, traits, closures, pub, manifest). Grammar: [grammar.ebnf](grammar.ebnf). Worked sample: [examples/v02_syntax.vc](../examples/v02_syntax.vc) + [examples/util.vc](../examples/util.vc). These decisions resolve the pre-v0.2 planning questions; where an older snippet in `decisions.md` differs, this document and the grammar win.

## Fixed decisions

| Topic | Decision |
|---|---|
| Call style | Free functions only: `f(a, b)`. Constructors are associated functions: `Vec::new()`, `Map::new()`. No methods — `v.push(x)` is not valid; write `push(v, x)`. |
| Mutating operations | First argument is the receiver and must be a `var` binding: `push(v, x)`, `pop(v)`, `set(v, i, x)`, `clear(v)`, `insert(m, k, x)`, `remove(m, k)`. Indexed/field assignment (`v[i] = x`, `p.x = x`) likewise requires a `var` root. |
| Enum variants | Always qualified: `Shape::Circle(r)`, `Option::Some(x)`, `Result::Err(e)`. No bare variant names. |
| Generic types | `Vec<T>`, `Map<K, V>`, `Option<T>`, `Result<T, E>` are builtin generic types in v0.2–v0.3. User-defined generics arrive in v0.4. Empty collections need an annotation: `let v: Vec<i64> = Vec::new();`. |
| Modules | Flat files in the entry file's directory. `use foo::bar;` / `use foo::{bar, Baz};` imports from `foo.vc`. No `pub` until v0.4 (everything is visible to importers). Acyclic. Entry file defines `main`. Manifest `vice.toml` is v0.4. |
| Integer overflow | `i64` `+`, `-`, `*`, unary `-` wrap (two's complement); `/` and `%` abort with `E0601` on zero or `i64::MIN / -1`. No implicit conversions. |
| Target platform | Linux x86_64 only through v0.5 (dev, CI, bootstrap). The backend emits native x86-64 assembly directly (no C99 output); other OSes are untested/unsupported until post-self-hosting. |
| Syntax regularity | Mandatory braces, mandatory parentheses around `if`/`while`/`match` operands, mandatory `;`, fixed precedence table. Trailing commas allowed in comma-separated lists. Comments are `//` and non-nested `/* */`. |

## Functions and statements

```vice
fn name(a: i64, b: String) -> Result<i64, String> { ... }
fn main() { ... }                       // entry point; no params, no return value
```

- `let` = immutable binding, `var` = mutable binding; optional type annotation (`let x: i64 = 1;`), otherwise inferred from the initializer.
- Statement forms: `let`/`var`, assignment, `if`/`else if`/`else`, `while`, `match`, `return`, expression statement.
- `if (cond) { ... } else if (cond) { ... } else { ... }`, `while (cond) { ... }`.
- `return;` is only valid in functions returning `()`; `return e;` only where the type matches.

## Structs, enums, match

```vice
struct Point { x: i64, y: i64 }

let p = Point { x: 1, y: 2 };
p.x                                      // field read (works on let or var)
var q = Point { x: 1, y: 2 };
q.x = 3;                                 // field write requires var

enum Shape { Circle(i64), Rect(i64, i64), Empty }

match (shape) {
    Shape::Circle(r) => { ... }
    Shape::Rect(w, h) => { ... }
    Shape::Empty => { ... }
}
```

- Structs/enums are values (copy on assignment/passing; see `decisions.md` §4).
- `match` is a **statement**: parenthesized scrutinee, brace-delimited arms, block bodies; no arm commas.
- Patterns: `_` wildcard, literals, variable binding, `Enum::Variant`, `Enum::Variant(p1, p2)`. Struct patterns are deferred.
- Matching must be exhaustive (all enum variants / `true` + `false`; integers/strings require `_` or a catch-all binding). The checker's return-path analysis treats an exhaustive `match` whose arms all return as returning.

## Option, Result, and `?`

- Builtin enums: `Option<T>` = `Option::Some(T) | Option::None`; `Result<T, E>` = `Result::Ok(T) | Result::Err(E)`.
- `expr?` is postfix: if `expr` is `Result::Err(e)`, return `Result::Err(e)` from the enclosing function; otherwise unwrap `Result::Ok(v)`.
- `?` is valid only in functions returning `Result<T, E>` and requires the error type `E` to match **exactly** (no `From`/conversion in v0.2–v0.5). It does not apply to `Option` in v0.2 (use `match`).

## Arrays, `Vec<T>`, `Map<K, V>`, `String`

- Fixed array type `[T; N]`; literals `[e1, e2, e3]` and repeat `[e; n]`; read `a[i]`, write `a[i] = e` (var); `len(a)`.
- `Vec` and `Map` constructors: `Vec::new()`, `Vec::with_capacity(n)`, `Map::new()`. All other operations are free functions (`push`, `pop`, `get`, `set`, `len`, `is_empty`, `clear`, `insert`, `contains_key`, `remove`).
- Indexing `v[i]` requires `0 <= i < len(v)`; out-of-range aborts with a runtime error; `get(v, i)` returns `Option<T>`. `Map` keys: `String` and `i64` only through v0.5; iteration order is insertion order (deterministic).
- `String` is immutable UTF-8; `+` concatenates; comparisons are byte-wise; `len(s)`, `byte_at(s, i)`, `slice(s, start, end)` (checked), `to_i64(s)`, `to_f64(s)`, `from_byte(c)`, `join(v, sep)`, `to_string(x)`. No `s[i]`.
- Full stdlib list: [decisions.md](decisions.md) §6.

## Modules and entry file

```
myproj/
  main.vc        # entry: vice run main.vc; must define fn main()
  util.vc        # module `util`
  lexer.vc       # module `lexer`
```

- `use util::{clamp, Pair};` imports names from `util.vc`, resolved as a sibling of the **entry** file's directory. A module may import others; cycles are a compile error.
- Functions, structs, and enums are imported unqualified after `use`. Everything in a module is visible to importers; no `pub` keyword until v0.4.
- Name collisions (imported vs local, two imports, duplicate top-level items) are compile errors. Importing a name that does not exist is a compile error.
- Stdlib names are always in scope (prelude) and cannot be redefined. User function calls use bare names; other paths (`a::b::c`) are rejected until modules/nested paths exist.
- Single-file programs (like `hello.vc`) need no imports and work unchanged.

## Numerics and printing

- `i64`: wrapping `+ - *` and unary `-`; `/ %` abort on zero or `i64::MIN / -1` (`E0601`).
- `f64`: IEEE 754; `/` by zero yields infinity/NaN; comparisons follow IEEE 754.
- `print`/`eprint`: newline-terminated; scalars and `String`; floats use `%.15g` formatting (e.g. `3.75`, `1`; known shortcut—not full shortest-round-trip formatting, see decisions §9); bools print `true`/`false`. No format mini-language.

## Deferred beyond v0.2

- Methods/dot-call syntax, operator overloading, struct patterns, `match` expressions, `if` expressions, `else` on `while`, `loop`, `break`/`continue`, string interpolation, macros.
- `Option` `?`, error conversion with `?`, nested modules/directories, visibility enforcement for `pub`, re-exports, import aliases, `use foo::*`, package system (post-v0.5), trait objects/associated types/generic impls.
- v0.4 implemented items (user generics, traits/impls with static dispatch, closures, optional `pub`, `vice.toml`) are documented in the additions section above.


## v0.4 additions (implemented)

- **Generics:** `fn id<T>(x: T) -> T`, `struct Box<T> { value: T }`, `enum Maybe<T> { Some(T), None }`; nested user generic types are monomorphized. Type arguments at calls are inferred from arguments and expected result types (bidirectional), with `let x: T = ...` / return types providing the expected type. Generic bounds: `fn render<T: Show>(x: T) -> String`. Type parameters cannot be explicitly supplied with turbofish syntax; annotate a binding or return type when inference needs help.
- **Traits:** `trait Show { fn show(x: Self) -> String; }`; `impl Show for i64 { fn show(x: i64) -> String { ... } }`. Trait methods are called explicitly with `Trait::method(receiver, ...)`; dispatch is resolved statically to the unique impl for the receiver's concrete type (no trait objects, no dictionary passing, no blanket/generic impls). Impl methods must match the trait signature and all trait methods must be implemented; duplicate impls are rejected.
- **Closures:** `fn (x: i64) -> i64 { return x + 1; }` expressions with explicit parameter types (same syntax as named functions without a name), and function type annotations `fn (i64) -> i64`. Closures capture referenced outer variables by value (snapshot at closure creation; captures are immutable inside the closure). Captured owned values use RC handles and copy-on-write. Function values support calls, passing, returning and nesting; equality on function values is rejected (`E0409`).
- **Visibility:** `pub` is accepted before top-level items for forward compatibility; modules remain fully visible to importers through v0.5.
- **Manifest:** `vice.toml` in the project root with `name`, `version` (`x.y.z`), optional `entry` (default `src/main.vc`), and optional `[package]` section form. `vice check|run|build|test` use the manifest entry when no file is given; `vice fmt` formats all `src/*.vc` files in a manifest project when no path is given.
- **Diagnostics:** warnings use the same Exxxx registry with `severity: warning` and never fail compilation by default; JSON diagnostics gain optional `labels` and `fixits` arrays only when present. Unreachable statements emit warning `E0313`; duplicate top-level declarations carry a second label; missing `;` carries an insertion fix-it.
