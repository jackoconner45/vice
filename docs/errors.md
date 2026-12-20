# Vice Diagnostics and Error Codes

Status: implemented registry through v0.4/v0.6 (keeps the v0.1 codes).

v0.1 reports diagnostics with a stable code, a message, and a line/col span:

- Human format (stderr): `error[E0302]: cannot assign to immutable ... (at line L, col C)`
- JSON format (`vice --json <run|check|build|test> <file>`): one JSON object per line on stderr, keys
  `severity`, `code`, `message`, `line`, `col`, `end_line`, `end_col`, `notes`.
- Exit codes: `0` success, `1` compile or runtime error, `2` usage or I/O error.
- Each phase reports at most 20 diagnostics in deterministic source order. The parser
  recovers to `;`, `}`, the next top-level `fn`, or EOF; the checker continues after bad
  statements/functions without cascading errors.

Codes are never renumbered. Ranges are reserved by phase:

| Range | Phase |
|---|---|
| `E0000` | Internal/backend/toolchain or source-I/O failure |
| `E0001`–`E0099` | Lexer |
| `E0010` | Parser |
| `E0101`–`E0199` | Declarations / signatures (parser and checker) |
| `E0201`–`E0299` | Names and calls (checker) |
| `E0301`–`E0399` | Statements (checker) |
| `E0401`–`E0499` | Expressions (checker) |
| `E0501`–`E0599` | Runtime evaluation |
| `E0601`–`E0699` | Runtime arithmetic and I/O |
| `E0700`–`E0799` | Runtime bounds checks, assertions, and conversions |
| `E0800`–`E0899` | Monomorphization limits |
| `E0900`–`E0999` | Traits and impls |

## v0.1 code registry

### Internal / toolchain

| Code | Meaning |
|---|---|
| `E0000` | Internal compiler/backend/toolchain failure or source-module I/O failure (not a user syntax error). |

### Lexer

| Code | Meaning |
|---|---|
| `E0001` | Unexpected character. |
| `E0002` | Unterminated block comment. |
| `E0003` | Invalid float literal or integer literal out of range for `i64`. |
| `E0004` | Unterminated string literal (at EOF or before a newline). |
| `E0005` | Unknown string escape sequence. |

### Parser

| Code | Meaning |
|---|---|
| `E0010` | Syntax error: unexpected token, missing `;`/`)`/`}`/etc., or unexpected EOF. |
| `E0110` | Duplicate parameter name in a function declaration. |
| `E0111` | Unknown type name. |

### Checker

| Code | Meaning |
|---|---|
| `E0101` | Duplicate top-level item name (function, struct, enum, or trait), or redefining a builtin. |
| `E0102` | No `main` function found. |
| `E0103` | `main` must take no parameters and return no value. |
| `E0104` | Function may finish without returning a value (conservative `always_returns`). |
| `E0106` | `fn test_*` has parameters or a non-`()` return type (test runner). |
| `E0201` | Undefined variable. |
| `E0202` | Undefined function. |
| `E0203` | Wrong number of arguments to a builtin, user function, trait method, generic function type-argument list, or enum variant constructor. |
| `E0204` | Wrong argument type, or `print` given a `()` value. |
| `E0301` | Variable already declared in this scope. |
| `E0302` | Assignment to an immutable `let` variable. |
| `E0303` | Assignment value type does not match the variable's type. |
| `E0304` | `if` condition does not have type `bool`. |
| `E0305` | `while` condition does not have type `bool`. |
| `E0306` | `return` value type does not match the function return type. |
| `E0401` | Binary operator cannot be applied to the operand types. |
| `E0402` | Unary `-`/`!` cannot be applied to the operand type. |

### Runtime (native backend)

Codes `E0501`–`E0506` are historical v0.1 interpreter codes; the native compiler enforces them statically. The native runtime emits `E0601` (integer `/`/`%`), `E0701` (index/bounds/`byte_at`), `E0702` (invalid `slice`), `E0703` (`assert`/`assert_eq`), and `E0704` (invalid `from_byte`/capacity); `E0602` is reported by the library runner when capturing output fails.

| Code | Meaning |
|---|---|
| `E0501` | Undefined variable (defensive; normally caught by the checker). |
| `E0502` | Condition did not evaluate to `bool`. |
| `E0503` | Invalid unary operand. |
| `E0504` | Undefined function (defensive; normally caught by the checker). |
| `E0505` | Invalid operands for a binary operator. |
| `E0506` | Cannot `print` a `()` value. |
| `E0601` | Integer division/remainder by zero or overflow (`i64::MIN / -1`). |
| `E0602` | Failed to write program output. |

## v0.2 additions

### Declarations, imports, and types

| Code | Meaning |
|---|---|
| `E0112` | Duplicate struct field. |
| `E0113` | Duplicate enum variant. |
| `E0120` | Imported module file not found. |
| `E0121` | Import cycle. |
| `E0122` | Import collides with a local or previously imported name. |
| `E0123` | Imported name does not exist in the target module. |
| `E0124` | Imported module is not declared in `vice.toml` `[deps]`. |
| `E0125` | Declared `[deps]` dependency was not found in the library directory. |
| `E0111` | Unknown type, wrong type-argument count, invalid array length, or unsupported `Map` key type (only `String`/`i64` in v0.2–v0.5). |

### Statements, patterns, and expressions

| Code | Meaning |
|---|---|
| `E0307` | Non-exhaustive `match`. |
| `E0308` | Pattern does not match the scrutinee type, or an enum value does not match the expected enum type. |
| `E0309` | Mutating builtin called with a non-variable receiver. |
| `E0310` | Invalid assignment target. |
| `E0311` | Duplicate binding name in a pattern. |
| `E0403` | Cannot infer type arguments for `Vec`/`Map`/`Option`/`Result` (add an annotation). |
| `E0404` | Unknown struct field or field access on a non-struct. |
| `E0405` | Invalid index type or indexing a non-array/non-`Vec` value. |
| `E0406` | Unknown struct in a struct literal. |
| `E0407` | Unknown enum variant. |
| `E0408` | Wrong number of fields in an enum variant pattern. |
| `E0409` | Type does not support equality. |
| `E0410` | Invalid `?` (non-`Result`, outside a `Result` function, or error-type mismatch). |
| `E0412` | Duplicate, unknown, or missing field in a struct literal. |

### Runtime

| Code | Meaning |
|---|---|
| `E0701` | Index out of bounds (array/`Vec`/string `byte_at`). |
| `E0702` | Invalid string slice (bounds violation or non-UTF-8-boundary split). |
| `E0703` | `assert`/`assert_eq` failure. |
| `E0704` | Invalid numeric value (e.g. `from_byte` outside `0..=255`, negative capacity). |

## v0.4 additions

JSON diagnostics are backward-compatible: `labels` and `fixits` keys are emitted only when non-empty.
Warnings are diagnostics with `"severity":"warning"` and do not fail the build.

### Generics / monomorphization

| Code | Meaning |
|---|---|
| `E0801` | Total monomorphization limit exceeded (4,096 concrete instantiations per compilation). |
| `E0802` | Per-generic-definition monomorphization limit exceeded (256 instantiations of one generic definition). |

### Traits and impls

| Code | Meaning |
|---|---|
| `E0901` | Unknown trait in a bound, impl, or trait call. |
| `E0902` | Generic trait bound not satisfied by the concrete type argument. |
| `E0903` | Duplicate trait impl or duplicate trait/impl method name. |
| `E0904` | Unknown trait method, invalid trait method declaration (first parameter must be `Self`), or generic impl method. |
| `E0905` | Impl is missing a method required by the trait. |
| `E0906` | Impl method signature does not match the trait declaration. |
| `E0907` | No impl of the trait exists for the concrete receiver type. |

### Warnings and extended diagnostics

| Code | Meaning |
|---|---|
| `E0313` | Warning: unreachable statement after a diverging statement (`return`, exhaustive returning `match`/`if`, or `exit`). |

Diagnostic JSON fields `labels` (`{line,col,end_line,end_col,message,primary}`) and
`fixits` (`{line,col,end_line,end_col,replacement,message}`) are optional additions.
