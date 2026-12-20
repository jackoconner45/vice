# Self-hosting and the stage0 freeze

The Rust compiler in `src/` is **stage0**. It is frozen at the git tag
`stage0-freeze` and is kept only as the offline bootstrap and semantic oracle.
No new compiler features are developed in Rust: all compiler development happens
in Vice under `stage1/`.

If the frozen oracle has a bug that blocks parity, stop and ask the user before
touching stage0. Any approved fix must be recorded as an intentional change to
the freeze baseline (see below).

## Layout

```
stage1/
  vice.toml        # manifest: name = "vice-stage1", version = "0.6.0"
  src/main.vc      # compiler entry point
  src/*.vc         # flat modules next to the entry file
```

`stage1/src/` contains only Vice source; no Rust. The self-hosted compiler
implements the full v0.6 language surface (including generics, traits, and
closures so it can compile arbitrary v0.6 programs) and all CLI commands:
`run`, `build`, `check`, `fmt`, `test`, `--version`, `--json`, and
manifest-aware no-arg invocation.

## Build and use

Bootstrap the self-hosted compiler once using the frozen stage0:

```sh
cargo build --release --offline
target/release/vice build stage1/src/main.vc -o build/vice
```

Use it day-to-day in place of stage0:

```sh
build/vice check hello.vc
build/vice run hello.vc
build/vice build hello.vc -o hello
build/vice test tests/golden/test_suite.vc
build/vice fmt --check src/main.vc
```

## Bootstrap chain

```
stage0 (frozen Rust)  builds stage1
stage1                builds stage2
stage2                builds stage3
```

A successful self-host requires:

- Fixpoint: `stage1`, `stage2`, and `stage3` are byte-identical (`stage1` and
  `stage2` produce the same output for the compiler's own source).
- Full parity: stage1 matches stage0 behavior on the conformance and
  differential suites.
- `stage1/src/` contains only `.vc` sources and the frozen stage0 is unchanged.

Determinism note: GNU ld records the input object basename in the output
symbol table. Stage1 reads its own embedded `vice-<pid>-<n>.o` symbol-table
basename and reuses it when linking its own output, so the stage0-built
`stage1`, the stage1-built `stage2`, and the stage2-built `stage3` are exactly
byte-identical.

## Gate scripts

- `scripts/bootstrap_gate.sh [--skip-conformance]` — verifies the stage0 freeze,
  rebuilds the stage0/stage1/stage2/stage3 chain, checks the byte-identical
  fixpoint, confirms `stage1/` has no Rust or non-`.vc` sources, and runs
  conformance and differential parity with stage1. This is the CI fixpoint gate.
- `scripts/conformance.sh <vice>` — runs the golden pass/error/check_ok cases,
  CLI contract checks, `vice test` suite, 5k-LOC corpus build/run, formatter
  idempotence, and manifest-aware commands against one compiler binary.
- `scripts/differential_test.sh <vice-a> <vice-b>` — compares exit codes,
  stdout, and stderr of two compilers across check/`--json` check, run, test,
  fmt, and build/execute cases.

CI runs stage0's `cargo test`, the compile-time budget check, and
`bash scripts/bootstrap_gate.sh`.

## Changing the freeze baseline

Stage0 changes require explicit user approval. When approved, update the
baseline by committing the change and moving the tag:

```sh
git tag -f stage0-freeze
```

The gate then treats the new commit as the frozen oracle.
