# Vice

A general-purpose programming language designed for AI agents to write and for machines to run fast: C/Rust-class performance, memory safety, automatic memory management, and fast compilation. Eventually self-hosted.

This is an early work-in-progress. The compiler is currently a tree-walking interpreter written in Rust (the "stage0" bootstrap compiler); it will be replaced by a self-hosted Vice compiler.

Full design and roadmap: [vice.md](vice.md).

## Status

v0.1 — `vice run <file.vc>` works end-to-end: lexer → parser → type checker → tree-walking interpreter.

Supported so far: `fn` with typed params/returns, `let`/`var` with local type inference, `i64`, `f64`, `bool`, `String`, `()`, `if`/`else if`/`else`, `while`, `return`, function calls, arithmetic/comparison/logic operators, `print`, `//` and `/* */` comments.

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
docs/grammar.ebnf  v0.2 surface grammar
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
```

Target platform for development and CI through v0.5: Linux x86_64.
