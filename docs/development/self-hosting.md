# Self-hosting and the stage0 freeze

[Stage1](../../compiler/src/main.vc) is the active compiler entry, with its
implementation split across flat modules in [compiler/src/](../../compiler/src/).
The modules are loaded as sibling `.vc` files from the entry directory. The
[frozen Rust compiler](../../src/) builds it offline and provides a
comparison for the shared language subset. Make compiler changes in compiler/.

## Build from a checkout

Use Linux x86-64, Bash, Rust with Cargo, GNU binutils, a `cc` linker driver,
libc and standard Linux command-line tools. Development checks also use Git,
Python 3 and `flock`. Stage1 calls `as` and `cc` by name and ignores `CC`.
It uses `find` for formatting, `mkdir` for project creation, GNU `mktemp` for
temporary directories, `env` for subprocesses, GNU `date` for structured test
durations and `cp` for `--emit=asm` sidecars. It expects `/dev/stdout` and
`/dev/stderr`. `vice bench` additionally requires a checkout root with
Python 3 and `bench/gate.py`.

```sh
./dev build
build/vice check hello.vc
build/vice build hello.vc -o build/hello
build/hello
```

Each stage1 invocation creates a private directory under `TMPDIR` or `/tmp`
when generating native code. It holds `program.s`, `program.o` and, for
`run` and `test`, the executable. Use a writable directory that permits
execution. Stage1 cleans up after completion, tool errors and child failures.
Killing the compiler can leave a `vice.*` directory. Explicit build outputs
belong to the caller.

## What the bootstrap proves

If the local freeze tag is missing, run `bash scripts/fetch_stage0.sh` once.
CI fetches the tag and checks it against the approved commit. When origin
lacks the tag, the script obtains the pinned commit and creates the missing
local tag. A mismatch or remote access failure stops the check.

`./dev bootstrap` runs the [offline gate](../../scripts/bootstrap_gate.sh).

1. Compare `src/`, `Cargo.toml` and `Cargo.lock` with `stage0-freeze` and
   check that stage1 sources are Vice files.
2. Build the compiler source with stage0, then stage1, then stage2.
   Compare the resulting stage1, stage2 and stage3 executables byte for byte.
3. Check formatting, temporary-file isolation, [conformance](../../scripts/conformance.sh)
   and [stage0/stage1 differential cases](../../scripts/differential_test.sh).

Byte equality holds within the tested chain. Stage0's temporary object name
includes its process ID. Stage1 reads that name from its own binary and
emits it in an assembly `.file` directive. Independent bootstraps can differ
in ELF metadata. The tests compare selected behaviors. They do not prove
correctness for every program.

## Compiler source subset and stage1-only features

The compiler source under `compiler/src/` must stay within the language
subset accepted by frozen stage0 so the offline bootstrap and the
byte-identical fixpoint remain valid. Tests for shared language behavior
run in [conformance](../../scripts/conformance.sh) and the
[stage0/stage1 differential suite](../../scripts/differential_test.sh).

Language features supported only by the active compiler must not appear in
`compiler/src/` until the maintainer approves a baseline update under
[Changing the baseline](#changing-the-baseline). Test stage1-only language
features with the active compiler in `tests/language/` or
`tests/regression/`; name those fixtures with a `v07_` prefix so the
stage0 differential suite skips them. Do not add them to the stage0
differential suite.
If a feature is needed in compiler source, either keep an equivalent
frozen-stage0 subset or propose a baseline change with failing evidence
and parity tests before using it.

## Changing the baseline

Keep stage0 frozen unless the maintainer explicitly approves a baseline
change. The v0.7 iterative-destruction and optimized codegen/runtime
baseline updates are approved examples: `src/backend.rs` and `src/ir.rs`,
the `stage0-freeze` tag and the pin in
[fetch_stage0.sh](../../scripts/fetch_stage0.sh) were updated together with
full verification. If an oracle bug blocks parity, show the failing case first.
For an approved update, record the reason in [decisions](../decisions/index.md),
commit the stage0 changes, move `stage0-freeze` to the approved commit
and update the pin in [fetch_stage0.sh](../../scripts/fetch_stage0.sh).
Run [full verification](validation.md) and check a fresh clone before
publishing a release.
