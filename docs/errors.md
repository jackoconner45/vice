# Vice Diagnostics and Error Codes

v0.1 reports diagnostics with a stable code, a message, and a line/col span:

- Human format (stderr): `error[E0302]: cannot assign to immutable ... (at line L, col C)`
- JSON format (`vice --json <run|check> <file>`): one JSON object per line on stderr, keys
  `severity`, `code`, `message`, `line`, `col`, `end_line`, `end_col`, `notes`.
- Exit codes: `0` success, `1` compile or runtime error, `2` usage or I/O error.
- Each phase reports at most 20 diagnostics in deterministic source order. The parser
  recovers to `;`, `}`, the next top-level `fn`, or EOF; the checker continues after bad
  statements/functions without cascading errors.

Codes are never renumbered. Ranges are reserved by phase:

| Range | Phase |
|---|---|
| `E0001`–`E0099` | Lexer |
| `E0010` | Parser |
| `E0101`–`E0199` | Declarations / signatures (parser and checker) |
| `E0201`–`E0299` | Names and calls (checker) |
| `E0301`–`E0399` | Statements (checker) |
| `E0401`–`E0499` | Expressions (checker) |
| `E0501`–`E0599` | Runtime evaluation |
| `E0601`–`E0699` | Runtime arithmetic and I/O |

## v0.1 code registry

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
| `E0101` | Duplicate function name, or redefining the `print` builtin. |
| `E0102` | No `main` function found. |
| `E0103` | `main` must take no parameters and return no value. |
| `E0104` | Function may finish without returning a value (conservative `always_returns`). |
| `E0201` | Undefined variable. |
| `E0202` | Undefined function. |
| `E0203` | Wrong number of arguments to `print` or a user function. |
| `E0204` | Wrong argument type, or `print` given a `()` value. |
| `E0301` | Variable already declared in this scope, or assignment to an undefined variable. |
| `E0302` | Assignment to an immutable `let` variable. |
| `E0303` | Assignment value type does not match the variable's type. |
| `E0304` | `if` condition does not have type `bool`. |
| `E0305` | `while` condition does not have type `bool`. |
| `E0306` | `return` value type does not match the function return type. |
| `E0401` | Binary operator cannot be applied to the operand types. |
| `E0402` | Unary `-`/`!` cannot be applied to the operand type. |

### Runtime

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
