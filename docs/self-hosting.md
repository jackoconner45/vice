# Self-hosting and the stage0 freeze

The Rust compiler in `src/` is **stage0**. It is frozen at the git tag
`stage0-freeze` and is kept only as the offline bootstrap and semantic oracle.
No new compiler features are developed in Rust: all self-hosting work happens in
Vice under `stage1/`.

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

`stage1/src/` contains only Vice source; no Rust.

## Bootstrap chain

```
stage0 (frozen Rust)  builds stage1
stage1                builds stage2
stage2                builds stage3
```

A successful self-host requires:

- Fixpoint: `stage2` and `stage3` are byte-identical (stage1 and stage2 produce
  the same output for the compiler's own source).
- Full parity: `stage1` built by stage0 matches `stage2` built by stage1, and
  stage1 matches stage0 behavior on the conformance/differential suites.

## Scripts

- `scripts/conformance.sh <vice>` — runs the golden pass/error/check_ok cases,
  CLI contract checks, `vice test` suite, 5k-LOC corpus build/run, formatter
  idempotence, and manifest-aware commands against one compiler binary.
- `scripts/differential_test.sh <vice-a> <vice-b>` — compares exit codes,
  stdout, and stderr of two compilers across check/--json check, run, test,
  fmt, and build/execute cases.
- `scripts/bootstrap_gate.sh [--skip-conformance]` — verifies the stage0 freeze,
  rebuilds the stage0/stage1/stage2/stage3 chain, checks the byte-identical
  fixpoint, confirms `stage1/` has no Rust or non-`.vc` sources, and runs
  conformance and differential parity with stage1.

The gate expects `stage1/src/main.vc` to exist; before the compiler is
implemented it exits with a clear missing-source error.

## Changing the freeze baseline

Stage0 changes require explicit user approval. When approved, update the
baseline by committing the change and moving the tag:

```sh
git tag -f stage0-freeze
```

The gate then treats the new commit as the frozen oracle.
