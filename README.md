# Vice

Vice is a self-hosted language for Linux x86-64. It pairs explicit types and
control flow with automatic memory management. The compiler emits native
code and offers structured diagnostics for editors and AI agents.

```vice
fn main() {
    var names: Vec<String> = Vec::new();
    push(names, "Vice");
    match (get(names, 0)) {
        Option::Some(name) => { print("Hello, " + name + "!"); }
        Option::None => { print("No names yet"); }
    }
}
```

## Install

Install from a checkout with Bash, Rust and Cargo, GNU binutils, a C toolchain
and standard Linux utilities. The [installer](scripts/install.sh) copies Vice
to `~/.vice/bin`, installs libraries in `~/.vice/libs` and updates your shell
startup files. Open a new shell to pick up the PATH change.

```sh
./dev build
bash scripts/install.sh
```

For installation without a checkout, see the [CLI guide](docs/cli.md).

## Try it without installing

From the checkout after `./dev build`, these commands check and run
[hello.vc](hello.vc). The second prints `Hello, Vice!`.

```sh
build/vice check hello.vc
build/vice run hello.vc
```

Bundled libraries include `math`, `io`, `string`, `fs`, `path`, `time`, `random`, `os`, `collections`, `convert`, `net`, and `tui`.
Use the checkout's libraries for the [standard library demo](examples/stdlib_demo/src/main.vc).

```sh
VICE_LIBS="$PWD/libs" build/vice run examples/stdlib_demo/src/main.vc
```

For a small WebSocket chat app on port 5050 with a TCP/UDP relay switch, see
the [web_chat example](examples/web_chat/).

## Find your way

- [Documentation](docs/index.md) · [Language reference](docs/language/reference.md) · [Standard library](docs/stdlib/index.md)
- [Compiler architecture](docs/architecture/compiler.md) · [Measured performance](bench/results/RESULTS.md)
- [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

For development, start a [task worktree](docs/development/worktrees.md).
Use `./dev check` during editing and [`./dev verify`](docs/development/validation.md)
on a clean commit before integration.
