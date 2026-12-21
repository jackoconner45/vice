# Vice

## Install

```sh
curl -fsSL https://github.com/jackoconner45/vice/raw/main/scripts/install.sh | bash
```

This installs `vice` to `~/.vice/bin/vice`, bundled standard libraries to `~/.vice/libs/`, and adds `~/.vice/bin` to your shell `PATH`.

A general-purpose programming language designed for AI agents to write and for machines to run fast: C/Rust-class performance, memory safety, automatic memory management, and fast compilation. Self-hosted.

The compiler is written in Vice (`stage1/`) and reaches a byte-identical bootstrap fixpoint against the frozen Rust stage0 compiler (`src/`, tag `stage0-freeze`), kept only as the offline bootstrap and semantic oracle.

Full design and roadmap: [vice.md](vice.md).

## Status

v0.5 and v0.6 complete — the full loop works in the self-hosted stage1 compiler as well as frozen stage0: lexer → parser → type checker with monomorphized generics/traits/closures → typed IR with explicit RC ops → optimized native x86-64 backend. `vice run` compiles to a native executable and runs it; `vice build` emits the executable (manifest-aware via `vice.toml`); `vice fmt` formats canonically; `vice test` discovers and runs `fn test_*` functions. The v0.6 RC gate passes on all four workloads (worst wall 1.43x C, worst peak RSS 1.24x C; see [bench/RESULTS.md](bench/RESULTS.md)).

Supported so far: `fn` with typed params/returns, generic functions/structs/enums with worklist monomorphization and limits, traits/impls with static dispatch and generic bounds, closures with value capture, `let`/`var` with local inference and annotations, `i64`, `f64`, `bool`, `String`, `()`, structs, enums/ADTs with exhaustive `match`, `Option`/`Result` and `?`, fixed arrays, `Vec<T>`/`Map<K,V>` with COW value semantics, flat modules with explicit `use` imports, `vice.toml` manifest with `[deps]`, bundled standard libraries installed under `~/.vice/libs/`, `if`/`else if`/`else`, `while`, `return`, calls, operators, `print`/`eprint`, `String`/collection ops, minimal file/assert/process stdlib, `//` and `/* */` comments, and reference-counted heap values with liveness-based `Dup`/`Drop` lowering and an assert-based ownership verifier. Diagnostics include stable codes, JSON output, optional multi-span labels/fixits, and deterministic warnings ([docs/errors.md](docs/errors.md)).

Self-hosting is complete: stage0 builds stage1, stage1 builds stage2, stage2 builds stage3, and stage1 == stage2 == stage3 byte-for-byte (see [docs/self-hosting.md](docs/self-hosting.md)). All compiler development now happens in Vice under `stage1/`. The measured v0.6 gate passes with borrowed builtin arguments/ownership elision, uniqueness-based in-place COW, compact 16-byte headers, tagless two-variant enums + static unit singletons, specialized drops, and a small-object pool/reuse allocator; static Perceus reuse specialization was not needed (revisit trigger: >2.0x C or >25% RC profile; see docs/decisions.md).

## Quick start

Requires a Rust toolchain (only to build the frozen stage0 bootstrap once), GNU `as`, a `cc` linker driver (no C source is generated; `cc` only links the assembled object against libc), and the standard Linux tools `find`, `mkdir`, GNU `mktemp`, and `env` (temporary files use `TMPDIR` or `/tmp`, and the CLI uses `/dev/stdout` and `/dev/stderr`). The assembler and linker are invoked as fixed `as` and `cc` commands; `CC` is not read. Linux x86-64 only for now.

```sh
# Bootstrap the Vice-written compiler using frozen stage0
mkdir -p build
cargo build --release --offline
target/release/vice build stage1/src/main.vc -o build/vice

# Use the self-hosted compiler day-to-day
build/vice run hello.vc
```

```
Hello, Vice!
```

Install from a local checkout (libraries go to `~/.vice/libs/`, shared by standard and future remotely installed libraries; `vice` goes to `~/.vice/bin` unless `PREFIX` is set; the install directory is added to your shell `PATH`):

```sh
bash scripts/install.sh
```

Bundled libraries live in `libs/` and include `math`, `io`, `string`, `fs`, `path`, `time`, `random`, `os`, `collections`, and `convert`. Projects declare library names in `vice.toml` under `[deps]` (versions are not enforced yet; `name = "0.1.0"` is accepted for forward compatibility) and import them with normal `use` statements. Manifest projects may only import bundled libraries declared in `[deps]`, and every declared dependency must exist in the library directory. Set `VICE_LIBS` to override the default `~/.vice/libs/` location during development; the loader checks the project directory first.

```vice
use math::{sqrt};
fn main() { print(sqrt(9.0)); }
```

Verify the full bootstrap fixpoint (stage0 → stage1 → stage2 → stage3 byte-identical), conformance, and stage0/stage1 differential parity:

```sh
bash scripts/bootstrap_gate.sh
```

Stage1 is the development line. The active compile-time budget and gate run against the bootstrapped stage1 compiler:

```sh
bash scripts/bootstrap_gate.sh
bash scripts/compile_budget.sh --check
```

The frozen Rust stage0's historical tests (`tests/lang.rs`, `tests/cli.rs`, `tests/golden.rs`) remain in the repository as the frozen oracle's test suite, but are not part of the active CI gate. Active coverage lives in `tests/golden/`, `scripts/conformance.sh`, and `scripts/differential_test.sh`, and runs against stage1.

## CLI

```sh
vice run <file.vc>              # compile to native code and execute
vice build <file.vc> [-o out]   # compile to a native executable (default: ./<stem>)
vice check <file.vc>            # typecheck only; silent on success, never runs main
vice fmt [--check] <file.vc>    # canonical formatter (in place, or --check for CI)
vice test <file.vc>             # discover and run fn test_* functions
vice create <name>              # create ./<name>/ with vice.toml and src/main.vc
vice run <file.vc> [args...]    # pass process arguments to the program
vice check|run|build|test       # no file argument: use vice.toml entry (src/main.vc)
vice fmt [--check]              # no path: format all src/*.vc in the vice.toml project
vice --json <run|check|build|test> <file>
                                # diagnostics as one JSON object per line on stderr
vice --version                  # prints `vice 0.6.0`
```

`--json` is a global flag placed before the subcommand. Diagnostics always go to stderr; program stdout is untouched. Exit codes: `0` success, `1` compile or runtime error, `2` usage, I/O, or toolchain error.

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
libs/           bundled standard libraries (installed to ~/.vice/libs/)
vice.md         full language design and roadmap
docs/research.md   background research and prior-art notes
docs/decisions.md  concrete decisions for v0.2–v0.6 (IR ownership, RC gate, generics, String/Vec, budgets, stdlib, growth gate)
docs/syntax.md     pinned v0.2 surface syntax, module layout, platform rules
docs/grammar.ebnf  v0.2 surface grammar + implemented v0.4 extensions
docs/errors.md     error code registry (v0.1 through v0.6)
docs/self-hosting.md  bootstrap chain, frozen stage0 rules, and gate commands
examples/       v0.2 golden syntax sample + stdlib example projects (vice.toml + src/)
stage1/         self-hosted Vice compiler (Vice source only; vice.toml + src/*.vc)
scripts/install.sh  install stage1 compiler + bundled libs + PATH (~/.vice/{bin,libs})
scripts/compile_budget.sh  compile-time budget gate for bootstrapped stage1 (CI)
scripts/conformance.sh     golden/CLI/corpus conformance against one compiler binary
scripts/differential_test.sh  stage0 vs stage1 parity check
scripts/bootstrap_gate.sh  freeze check + stage0→stage1→stage2→stage3 fixpoint gate
.github/workflows/ci.yml   CI: bootstrap fixpoint + stage1 conformance/differential + stage1 fmt check + stage1 compile-time budget on ubuntu-24.04
src/            frozen Rust stage0 compiler (tag stage0-freeze; offline bootstrap + semantic oracle)
  lexer.rs      source -> tokens
  loader.rs     project/module loader + multi-file diagnostic mapping
  format.rs     canonical formatter (vice fmt)
  manifest.rs   vice.toml parser / project entry resolution
  ast.rs        syntax tree and types
  parser.rs     tokens -> AST
  checker.rs    static type checking + Expr type annotations
  ir.rs         typed three-address CFG IR + liveness-based ownership pass/verifier
  backend.rs    IR -> x86-64 assembly + RC runtime + assembler/linker driver
  main.rs       CLI
tests/lang.rs   frozen stage0 language tests (historical; active coverage is in tests/golden/ + scripts/)
tests/cli.rs    frozen stage0 CLI tests (historical)
tests/golden.rs frozen stage0 golden harness (historical)
tests/golden/   shared .vc cases + expectations used by stage1 conformance/differential
corpus/         5k-LOC compile-budget corpus
bench/          RC benchmark suite + C baselines (bench/run.sh smoke, bench/gate.py v0.6 measurements, bench/RESULTS.md)
```

Target platform for development and CI through v0.5: Linux x86_64.
