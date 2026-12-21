# Validation

Run `./dev` from the task worktree root. It uses that checkout's build outputs.

- `./dev build` bootstraps the compiler offline from frozen stage0.
- `./dev check` runs read-only formatting, self-check and smoke checks.
- `./dev test [all|language|stdlib|compiler|workflow]` runs the selected suite;
  the default is all. Language includes conformance, compiler includes bootstrap
  and differential checks, and workflow tests the development scripts.
- `./dev fmt [--check] [paths...]` formats sources, defaulting to stage1.
- `./dev bootstrap` runs the full bootstrap gate.
- `./dev bench compiler` checks compile budgets. `./dev bench runtime` runs
  runtime comparisons; add `--record` only to update tracked results deliberately.
- `./dev verify --quick` runs check; `./dev verify` runs the full gate, workflow
  and documentation checks, repository guards and compile budgets.
- `./dev clean` removes known generated outputs owned by the checkout.

For documentation changes check affected links and examples. Standard library
changes need formatting, focused tests and library conformance. Syntax and
diagnostic changes need positive, negative, JSON and formatting cases. Compiler
changes need relevant tests, bootstrap and compile budgets; ownership or backend
changes also need native and reference-counting regressions. Optimizations need
correctness checks and comparable before/after timings. Releases need full
verification, runtime benchmarks and an install smoke test.

`bash scripts/check_docs.sh` checks local Markdown links and requires a freshly
built `build/vice`; it also checks standalone Vice programs in the README.
The conformance suite runs the bundled examples.
