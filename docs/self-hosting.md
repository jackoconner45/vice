# Self-hosting and the stage0 freeze

The Rust compiler in `src/` is **stage0**. It is frozen at the git tag
`stage0-freeze` and is kept only as the offline bootstrap and semantic oracle.
**Stage1 is the development line**: no new compiler features are developed in
Rust: all compiler development happens in Vice under `stage1/`.

If the frozen oracle has a bug that blocks parity, stop and ask the user before
touching stage0. Any approved fix is a documented change to the freeze baseline
(see below): record the decision, update `src/`, commit, move `stage0-freeze`,
and re-run the full gate. Never change stage0 silently.

## Host toolchain and runtime dependencies

Linux x86-64 is required. Stage1 uses GNU `as` and the `cc` linker driver
by name and ignores `CC`. Other commands include `find` for formatting,
`mkdir` for project creation, GNU `mktemp` for temporary directories and
`env` for subprocesses. The compiler uses `/dev/stdout` and `/dev/stderr`.

Each native build uses a private directory under `TMPDIR` (default `/tmp`).
It holds the assembly, object and, for `run` and `test`, the executable.
Use a writable directory that permits execution. Stage1 cleans up on normal
completion, tool errors and child failures. Killing the compiler can leave
a `vice.*` directory behind. Explicit build outputs remain caller-owned.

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
mkdir -p build
cargo build --release --offline
target/release/vice build stage1/src/main.vc -o build/vice
```

Use it day-to-day in place of stage0:

```sh
build/vice check hello.vc
build/vice run hello.vc
build/vice build hello.vc -o build/hello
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
byte-identical. Temporary object directories are unique per build (`mktemp -d`)
and contain only the assembly file and object with that basename.

## Runtime and oracle mirroring

Stage1 is authoritative for the compiler, x86-64 codegen, and runtime. Frozen
stage0 retains an equivalent implementation only so it can bootstrap and serve
as the parity oracle. Do not apply stage1-only fixes or optimizations to stage0
unless the baseline is intentionally updated with explicit user approval (retag
process below). When a runtime bug or behavior is found, fix stage1, add parity
coverage, and update frozen stage0 only if the oracle itself is wrong and the
baseline change is approved.

## Gate scripts

For a fresh shallow clone, run `bash scripts/fetch_stage0.sh` once before
the bootstrap gate. CI does this after checkout. The script fetches
`stage0-freeze` from origin and checks its commit against the approved pin.
If origin has no tag, it fetches that exact commit and creates the missing
local tag. A different tag or remote access failure fails the check. The
bootstrap gate itself stays offline.

- `scripts/bootstrap_gate.sh [--skip-conformance]` — verifies the stage0 freeze,
  rebuilds the stage0/stage1/stage2/stage3 chain, checks the byte-identical
  fixpoint, confirms `stage1/` has no Rust or non-`.vc` sources, checks stage1
  source formatting, and runs expanded conformance and differential parity with
  stage1. This is the CI fixpoint gate.
- `scripts/conformance.sh <vice>` — runs the golden pass/error/check_ok cases,
  ported language/CLI behavior checks, `vice test` suite, 5k-LOC corpus
  build/run, formatter idempotence, stage1 source formatting, and manifest-aware
  commands against one compiler binary.
- `scripts/differential_test.sh <vice-a> <vice-b>` — compares exit codes, stdout,
  and stderr of two compilers across check/`--json` check, run, test, fmt, and
  build/execute cases, including the ported coverage.
- `scripts/compile_budget.sh --check` — bootstraps stage1 and enforces the
  active stage1 compile-time budget.

CI runs `python3 scripts/check_repo.py` from the repository root before and
after validation. It checks for unexpected root files, tracked ignored files,
binary artifacts and changes left in the checkout. Update `ROOT_FILES` when
adding a permanent root file. Keep deliberate binary test data in
`tests/fixtures/`. ELF executables and ignored paths still fail there.
Run `bash tests/ci.sh` to test both guards in disposable repositories.

CI builds frozen stage0 only as the bootstrap prerequisite, then runs stage1
formatting, `bash scripts/bootstrap_gate.sh`, and
`bash scripts/compile_budget.sh --check`. The frozen stage0 `cargo test` suite is
historical and is not an active CI gate.

## Changing the freeze baseline

Stage0 changes require explicit user approval. When approved, record the
baseline change in `docs/decisions.md`, update `src/`, commit the change, and
move the tag:

```sh
git tag -f stage0-freeze
```

Update the pinned commit in `scripts/fetch_stage0.sh` to the approved tag
target as part of the same baseline migration. Stage1 remains the
development line; this retag process exists only for an approved semantic
baseline change or an oracle bug fix.
