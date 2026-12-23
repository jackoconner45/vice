# Installing and using Vice

The [quick start](../README.md) builds the current checkout. To install without
a checkout, download and inspect the [installer](../scripts/install.sh) before
running it.

```sh
curl -fsSL https://raw.githubusercontent.com/jackoconner45/vice/main/scripts/install.sh -o install-vice.sh
less install-vice.sh
bash install-vice.sh
```

Outside a checkout the installer tries the latest Linux x86-64 release, then
falls back to building from the main branch with Cargo. Installed commands use
GNU `as` and `cc` to build programs. See the [host requirements](development/self-hosting.md).
Open a new shell or invoke `~/.vice/bin/vice` directly.

`PREFIX` changes the binary destination to `$PREFIX/bin/vice`. Libraries still
go to `~/.vice/libs`. Set `VICE_LIBS` to use another directory at compile time.

## Start a project

Use the current checkout build for `create`. The [tagged release](../CHANGELOG.md)
predates this command.

```sh
vice create demo
cd demo
vice check
vice run
vice build
./demo
```

The generated `vice.toml` names the project and its version. The default entry
is `src/main.vc`. See [library imports](stdlib/index.md) for dependency declarations.

## Commands

| Invocation | Behavior |
|---|---|
| `vice create NAME` | Create a new directory, manifest and entry file. Use letters, digits, underscores or hyphens. |
| `vice check [--all] [--deny-warnings] [FILE]` | Check the program without executing it. `--all` also checks unreachable function bodies; `--deny-warnings` exits 1 when a warning is reported. |
| `vice doc [--json] [FILE]` | List the declarations and signatures of the loaded modules without checking bodies. `--json` emits a versioned index for agent and editor tooling. |
| `vice explain [--json] CODE` | Print the documented rule for a diagnostic code and its reference anchor. `--json` emits `{"schema":1,"code","summary","docs"}`. |
| `vice build [FILE] [-o PATH] [--emit=asm] [--emit=ir]` | Write a native executable. The default name is the file stem or the manifest project name. `--emit` also writes `<output>.s` and/or `<output>.ir`. |
| `vice run [FILE [ARGS...]]` | Build and run. Specify a file to pass arguments to the program. |
| `vice test [--json] [FILE]` | Discover and run parameterless `fn test_*()` functions returning `()`. `--json` emits schema 1 results with captured output. |
| `vice bench [--json]` | From a checkout root, run `bench/gate.py`. `--json` prints environment and workload medians as schema 1 JSON. |
| `vice fmt [--check] [FILE]` | Format in place. With `--check`, report differences without writing. |
| `vice --version` | Print the compiler version. |

Omit the file in a project to use the manifest entry. Project formatting
covers `src/*.vc` without descending into subdirectories. Without a manifest,
`test` also looks for `main.vc` and then `src/main.vc`.

`vice check` accepts `todo("reason")` holes and reports each one as an
`E0413` warning. `--deny-warnings` exits 1 on that warning, and `build`, `run`
and `test` reject holes as errors.

`vice doc` lists function, struct, enum, trait and implementation declarations
from the loaded modules without running the checker. It reports declared names,
signatures and types, plus the source line and column. With `--json` the output
is a versioned object: `{"schema":1,"modules":[{"name","path","declarations":[...]}]}`.
Entry files use their file stem as the module name; imported modules keep
their module name.

`vice test --json` emits one schema 1 object on stdout:
`{"schema":1,"tests":[{"name":"test_x","status":"passed","duration_ms":1,"stdout":"","stderr":""}],"passed":1,"failed":0}`.
Each test runs separately so captured output is per test; `status` is `passed`
or `failed`. A failing test exits 1, and compile or signature errors use
schema 1 JSON diagnostics on stderr.

`vice build --emit=asm` keeps readable GNU assembly beside the executable as
`<output>.s`; `--emit=ir` writes the typed IR as `<output>.ir`. The flags may
repeat or be combined as `--emit=asm,ir`; unknown values exit 2.

`vice bench --json` runs `bench/gate.py --json` from the checkout root and
prints a schema 1 object with environment fields and per-workload medians,
ranges, ratios and pass status.

Place `--json` before `check`, `run`, `build` or `test` for line-delimited
[diagnostics](language/errors.md) on stderr. `--json=1` selects diagnostic
schema 1, which adds `"schema":1` as the first field of every diagnostic,
including runtime errors in built programs. Plain `--json` keeps the
unversioned object for compatibility with the frozen bootstrap compiler.
`vice test --json` after the command instead selects structured test output.
Program stdout stays separate. Usage and tool failures can still produce
plain text. Success returns 0,
compilation errors, failing tests and formatting differences return 1, and
invalid usage, I/O or toolchain failures generally return 2. A launched
program can return its own exit status.
