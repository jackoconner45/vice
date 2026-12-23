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
| `vice build [FILE] [-o PATH]` | Write a native executable. The default name is the file stem or the manifest project name. |
| `vice run [FILE [ARGS...]]` | Build and run. Specify a file to pass arguments to the program. |
| `vice test [FILE]` | Discover and run parameterless `fn test_*()` functions returning `()`. |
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

Place `--json` before `check`, `run`, `build` or `test` for line-delimited
[diagnostics](language/errors.md) on stderr. `--json=1` selects diagnostic
schema 1, which adds `"schema":1` as the first field of every diagnostic,
including runtime errors in built programs. Plain `--json` keeps the
unversioned object for compatibility with the frozen bootstrap compiler.
Program stdout stays separate. Usage and tool failures can still produce
plain text. Success returns 0,
compilation errors and formatting differences return 1, and invalid usage,
I/O or toolchain failures generally return 2. A launched program can return
its own exit status.
