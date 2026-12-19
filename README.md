# Vice

A general-purpose programming language designed for AI agents to write and for machines to run fast: C/Rust-class performance, memory safety, automatic memory management, and fast compilation. Eventually self-hosted.

This is an early work-in-progress. The compiler is currently a tree-walking interpreter written in Rust (the "stage0" bootstrap compiler); it will be replaced by a self-hosted Vice compiler.

Full design and roadmap: [vice.md](vice.md).

## Status

v0.1 complete — the full loop works: lexer → parser → type checker → tree-walking interpreter.

Supported so far: `fn` with typed params/returns, `let`/`var` with local type inference, `i64`, `f64`, `bool`, `String`, `()`, `if`/`else if`/`else`, `while`, `return`, function calls, arithmetic/comparison/logic operators, `print`, `//` and `/* */` comments. The parser and checker recover from errors, report multiple diagnostics per file (capped at 20, deterministic order), and have stable error codes ([docs/errors.md](docs/errors.md)).

Not yet: structs, enums/match, arrays/collections, modules, generics, traits, optimizer, native codegen, self-hosting.

## Quick start

Requires a Rust toolchain.

```sh
cargo run -- run hello.vc
```

```
Hello, Vice!
```

Run the tests:

```sh
cargo test
```

## CLI

```sh
vice run <file.vc>              # typecheck and execute
vice check <file.vc>            # typecheck only; silent on success, never runs main
vice --json <run|check> <file>  # diagnostics as one JSON object per line on stderr
vice --version                  # prints `vice 0.1.0`
```

`--json` is a global flag placed before the subcommand. Diagnostics always go to stderr; program stdout is untouched. Exit codes: `0` success, `1` compile or runtime error, `2` usage or I/O error.

## Example

```vice
fn fib(n: i64) -> i64 {
    if (n < 2) { return n; }
    return fib(n - 1) + fib(n - 2);
}

fn main() {
    print(fib(10));
}
```

## Repository layout

```
hello.vc        sample program
vice.md         full language design and roadmap
docs/research.md   background research and prior-art notes
docs/decisions.md  concrete decisions for v0.2–v0.6 (IR ownership, RC gate, generics, String/Vec, budgets, stdlib, growth gate)
docs/syntax.md     pinned v0.2 surface syntax, module layout, platform rules
docs/grammar.ebnf  v0.2 surface grammar + implemented v0.1 subset
docs/errors.md     v0.1 error code registry
examples/       v0.2 golden syntax sample (target, not yet compilable)
scripts/compile_budget.sh  compile-time budget gate (CI)
.github/workflows/ci.yml   CI: tests + compile-time budget on ubuntu-24.04
src/
  lexer.rs      source -> tokens
  ast.rs        syntax tree and types
  parser.rs     tokens -> AST
  checker.rs    static type checking
  interp.rs     tree-walking interpreter
  main.rs       CLI
tests/lang.rs   integration tests
tests/cli.rs    CLI-level tests (usage, missing file, check, --version, --json)
tests/golden.rs golden harness; tests/golden/ holds .vc cases + expectations
```

Target platform for development and CI through v0.5: Linux x86_64.
