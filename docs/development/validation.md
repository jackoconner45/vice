# Validation

Run `./dev` from the checkout root. Commands in the same checkout share a
lock with `scripts/task`. Separate worktrees can validate in parallel.

| Command | What it checks or changes |
|---|---|
| `./dev build` | Bootstrap `build/vice` offline using frozen stage0. |
| `./dev check` or `./dev verify --quick` | Rebuild, check stage1 formatting and types, then run hello.vc. |
| `./dev test` | Run the bootstrap gate and workflow tests. |
| `./dev test language` | Run conformance, including diagnostics, library tests and examples. |
| `./dev test stdlib` | Run the bundled library suite with this checkout's libraries. |
| `./dev test compiler` or `./dev bootstrap` | Verify the freeze, fixpoint, formatting, file isolation, conformance and differential parity. |
| `./dev test workflow` | Test CI guards, worktree management and the command wrapper. |
| `./dev fmt [--check] [files...]` | Format selected files or check without writing. Defaults to stage1 sources. |
| `./dev bench compiler` | Enforce the compile-time budgets. |
| `./dev bench runtime` | Compare outputs, time and peak memory with C. Add `--record` only to update the tracked reports. |
| `./dev verify` | Run the CI checks, including checkout cleanliness, quick checks, all tests, docs, reproducibility and compile budgets. |
| `bash scripts/release_check.sh` | Run verification, runtime/compute/scaling reports and the installer smoke test for a release. |
| `./dev clean` | Remove build/vice and known benchmark executables. Keep Cargo caches, local reports, profiles and scratch files. |

## Choosing checks

Use quick checks on uncommitted changes. Commit task files before full
verification so the cleanliness guard can detect anything validation changes.
If the freeze tag is missing, run `bash scripts/fetch_stage0.sh` first.

- For documentation, run `./dev build` then `python3 scripts/check_docs.py`
  after staging new Markdown files. The check covers local inline links
  and Markdown heading targets in tracked pages. It runs each `vice` block
  as a standalone program with checkout libraries. Use assertions to test
  results and `text` for fragments. Shell snippets and external URLs need
  separate checks.
- For library changes, check formatting on affected files and run the
  stdlib and language suites. The `tui` module includes unit tests in
  `tests/stdlib/tui_test.vc` and a pseudo-terminal lifecycle/input test in
  `tests/integration/tui_pty.py`; the `net` module has TCP, UDP, DNS and
  protocol loopback tests in `tests/stdlib/net_test.vc`, and the `web_chat`
  example is exercised in `--tcp` and `--udp` relay modes plus interactive
  WebSocket clients, HTTP client helpers and captured request headers by
  `tests/integration/web_chat.py`. All of them run in conformance.
- For syntax or diagnostics, cover valid and invalid input, JSON output and
  formatting. Run full verification for compiler changes.
- For ownership and backend changes, add native regression cases and run
  runtime benchmarks. Compare optimizations against the same baseline inputs.
- Compiler module imports and reachability are checked by
  `python3 tools/compiler_deps.py` inside the bootstrap gate.
- Set `VICE_VERIFY_IR=1` on `build`, `run` or `test` to verify lowered IR
  during development. `build/vice test compiler/src/main.vc` runs the verifier
  self-tests; `./dev bootstrap` enables the verifier for the stage1 self-build,
  conformance and differential runs. Normal builds do not run it.
- Before a release, run full verification, runtime benchmarks and an install
  smoke test in a disposable environment. Measure timings without competing jobs.
- Generated assembly sources must stay readable; `python3 scripts/check_asm.py`
  runs in the bootstrap gate and rejects encoded instruction directives.
