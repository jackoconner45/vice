# Diagnostics and error codes

Use `vice --json check file.vc` for machine-readable diagnostics. The global
`--json` flag also works before `build`, `run` and `test`. Each source
diagnostic occupies one line on stderr. Program stdout is separate.
Usage and tool failures can produce plain text even in JSON mode.

For example, `fn main(){ let a = 1; a=2; }` produces the following diagnostic.

```json
{"severity":"error","code":"E0302","message":"cannot mutate immutable `a` (declared with `let`)","line":1,"col":23,"end_line":1,"end_col":24,"notes":[]}
```

- Use the stable `code` for tooling. Warnings use the same numbering scheme
  with `"severity":"warning"` and allow compilation to continue.
- Lines and columns start at one. Spans exclude the end position. Columns
  count Unicode code points. Check `notes` for context such as a module name.
- Optional `labels` and `fixits` arrays contain spans and messages.
  A label includes `primary` and can point to an earlier declaration.
  A fix includes `replacement`. A zero-width span indicates an insertion,
  such as a missing semicolon.
- The lexer, parser, loader and checker each limit diagnostic collection
  to 20 entries per pass. The checker follows [reachable functions](reference.md#what-gets-checked).
  An unused body can have a syntax error without ever reaching type checking.

`vice --json=1` selects schema 1: each object starts with `"schema":1` and
otherwise keeps the fields above. Runtime errors from a program built or run
with that flag use the same versioned object. Plain `--json` keeps the
unversioned object so the frozen bootstrap compiler and the active compiler
remain byte-compatible. Use `vice explain [--json] CODE` to print the rule
behind a code and the anchor for its section on this page.

A successful check exits with 0. Compilation errors and runtime checks
normally exit with 1. Usage and entry file errors exit with 2. A program
can set its own exit status.

Keep published codes stable. Never renumber or reuse them.

## Lexer and parser

| Code | Meaning |
|---|---|
| `E0001` | Unexpected character. |
| `E0002` | Unterminated block comment. |
| `E0003` | Invalid float literal or integer literal out of range for `i64`. |
| `E0004` | Unterminated string literal (at EOF or before a newline). |
| `E0005` | Unknown string escape sequence. |
| `E0010` | Syntax error such as an unexpected token, missing delimiter, or unexpected EOF. |

## Declarations, imports and types

| Code | Meaning |
|---|---|
| `E0101` | Duplicate top-level item name (function, struct, enum, or trait), or redefining a builtin. |
| `E0102` | No `main` function found. |
| `E0103` | `main` must take no parameters and return no value. |
| `E0104` | Function may finish without returning a value. |
| `E0106` | `fn test_*` has parameters or a non-`()` return type (test runner). |
| `E0110` | Duplicate parameter name in a function declaration. |
| `E0111` | Unknown type, wrong type-argument count, invalid array length or unsupported map key type. |
| `E0112` | Duplicate struct field. |
| `E0113` | Duplicate enum variant. |
| `E0114` | `borrow`, `own` or `inout` parameter effect on a closure parameter. |
| `E0120` | Imported module file not found. |
| `E0121` | Import cycle. |
| `E0122` | Import collides with a local or previously imported name. |
| `E0123` | Imported name does not exist in the target module. |
| `E0124` | Imported module is not declared in `vice.toml` `[deps]`. |
| `E0125` | Declared `[deps]` dependency was not found in the library directory. |

## Names and calls

| Code | Meaning |
|---|---|
| `E0201` | Undefined variable. |
| `E0202` | Undefined function. |
| `E0203` | Wrong number of arguments, an unknown/out-of-order named argument, or a missing required argument for a builtin, user function, generic function, trait method, or enum constructor. |
| `E0204` | Wrong argument type, invalid iteration source, non-call or non-unit `defer`, or `print` given a `()` value. |
| `E0205` | Invalid parameter-effect use, including an `inout` argument that is not a mutable variable, a borrowed value that is moved/retained/captured, or a `defer` referencing a mutable binding. |

## Statements and patterns

| Code | Meaning |
|---|---|
| `E0301` | Variable already declared in this scope. |
| `E0302` | Mutation of an immutable binding. |
| `E0303` | Assignment value type does not match the variable's type. |
| `E0304` | `if` condition does not have type `bool`. |
| `E0305` | `while` condition does not have type `bool`. |
| `E0306` | `return` value type does not match the function return type. |
| `E0307` | Non-exhaustive `match`. |
| `E0308` | Pattern does not match the scrutinee type, or an enum value does not match the expected enum type. |
| `E0309` | Mutating builtin called with a non-variable receiver. |
| `E0310` | Invalid assignment target. |
| `E0311` | Duplicate binding name in a pattern. |
| `E0313` | Warning for an unreachable statement after a diverging statement (`return`, exhaustive returning `match`/`if`, `exit` or `exit_now`). |

## Expressions

| Code | Meaning |
|---|---|
| `E0401` | Binary operator cannot be applied to the operand types. |
| `E0402` | Unary `-`/`!` cannot be applied to the operand type. |
| `E0403` | Type inference needs an annotation. |
| `E0404` | Unknown struct field or field access on a non-struct. |
| `E0405` | Invalid index type or indexing a non-array/non-`Vec` value. |
| `E0406` | Unknown struct in a struct literal. |
| `E0407` | Unknown enum variant. |
| `E0408` | Wrong number of fields in an enum variant pattern. |
| `E0409` | Type does not support equality. |
| `E0410` | Invalid `?` (non-`Result`/`Option`, outside a matching return type, or `Result` error-type mismatch). |
| `E0412` | Duplicate, unknown, or missing field in a struct literal. |
| `E0413` | `todo("reason")` hole. A warning during `vice check`; an error in `vice build`, `vice run`, `vice test` and under `--deny-warnings`. |

## Runtime

| Code | Meaning |
|---|---|
| `E0601` | Integer division or remainder by zero, or minimum `i64` divided by `-1` (including remainder). |
| `E0701` | Index out of bounds (array/`Vec`/string `byte_at`). |
| `E0702` | Invalid string slice (bounds violation or non-UTF-8-boundary split). |
| `E0703` | `assert`/`assert_eq` failure. |
| `E0704` | Invalid numeric value (e.g. `from_byte` outside `0..=255`, negative capacity). |

## Instantiation limits

| Code | Meaning |
|---|---|
| `E0801` | Total monomorphization limit exceeded (4,096 concrete instantiations per compilation). |
| `E0802` | Per-generic-definition monomorphization limit exceeded (256 instantiations of one generic definition). |

## Traits and impls

| Code | Meaning |
|---|---|
| `E0901` | Unknown trait in a bound, impl, or trait call. |
| `E0902` | Generic trait bound not satisfied by the concrete type argument. |
| `E0903` | Duplicate trait impl or duplicate trait/impl method name. |
| `E0904` | Unknown trait method, invalid trait method declaration (first parameter must be `Self`), or generic impl method. |
| `E0905` | Impl is missing a method required by the trait. |
| `E0906` | Impl method signature does not match the trait declaration. |
| `E0907` | No impl of the trait exists for the concrete receiver type. |

## Reserved historical codes

The bootstrap compiler reserves `E0000` for internal, toolchain and source
I/O failures and `E0602` for output failures. The old interpreter used
`E0501` through `E0506` for undefined variables, non-boolean conditions,
invalid unary operands, undefined functions, invalid binary operands and
printing unit, respectively. Stage1 checks these cases before execution.
