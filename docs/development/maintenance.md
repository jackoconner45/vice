# Debugging, measurement and releases

Run commands from a [task worktree](worktrees.md). Start with `./dev build`.

## Isolate a failure

First reproduce the issue with a minimal program. Keep experiments under
`build/experiments/`. These commands show the difference between checking
a program and executing it. The final command intentionally fails with
`E0601`.

```sh
build/vice --json check tests/runtime/check_ok/div_zero.vc
build/vice --json run tests/runtime/check_ok/div_zero.vc
```

For a suspected stage1 regression on shared syntax, run the same case through
`target/release/vice` and compare the exit status, stdout and stderr. Check
the [compiler phases](../architecture/compiler.md) before choosing a fix.
Add the smallest reproducer to [the suite](../../tests/compiler/COVERAGE.md). Use
`tests/language/pass/` for expected output, `errors/` for compile failures and
`check_ok/` for runtime failures.

## Measure a change

Take before and after measurements using identical inputs, tools and hardware.
Run one timing job at a time. Use [validation](validation.md) for the commands
and [recorded runtime results](../../bench/results/RESULTS.md) for the workload
scope; the [compiler and bootstrap baseline](../../bench/results/COMPILER.md)
records compile, bootstrap, module-overhead and profile measurements.
A runtime run writes reports to `build/reports/bench/`. Review both files
before committing an intentional `--record` update under `bench/results/`.
Removing an ownership-detach buffer, adding a compiler-stage copy or adding
an extra state transition requires before/after compile and runtime
measurements; keep the result in `bench/results/` or `build/reports/`.

To profile a compiler build with Linux perf, run the following where local
perf permissions allow it. Keep raw samples in this checkout.

```sh
mkdir -p build/profiles
perf record -o build/profiles/perf.data -- build/vice build compiler/src/main.vc -o build/profiled-vice
perf report -i build/profiles/perf.data
```

## Prepare a release

Follow the [compatibility, deprecation and release policy](../decisions/compatibility.md).

1. Reconcile the compiler version, manifests, release notes and [changelog](../../CHANGELOG.md).
   Distinguish features present on the release commit from later work.
2. Run `bash scripts/release_check.sh`. It runs `./dev verify`, the runtime
   gate, compute/scaling reports and the installer smoke test on a disposable
   home, and checks version metadata consistency.
3. Inspect differences against the previous recorded results; update
   [TRENDS.md](../../bench/results/TRENDS.md) with host, toolchain, inputs and
   medians when trends change.
4. Before publishing, verify that the release archive contains the intended
   executable and matching libraries. The [installer](../../scripts/install.sh)
   accepts `vice` or `bin/vice` and a top-level `libs/` directory.

The release check's install smoke test runs these checks; a manual run is
shown below when debugging an installer change.

```sh
./dev build
home=$(mktemp -d)
HOME="$home" PREFIX="$home/.vice" bash scripts/install.sh
HOME="$home" VICE_LIBS="$home/.vice/libs" "$home/.vice/bin/vice" run examples/stdlib_demo/src/main.vc > "$home/output"
diff -u examples/stdlib_demo/expected.stdout "$home/output"
```

Remove the disposable home after inspecting it. Publication and tag changes
are separate from validation.
