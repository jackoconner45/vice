# AGENTS.md

Vice is a self-hosted, general-purpose programming language designed for
AI agents to write and machines to execute efficiently.

Read these instructions before working in this repository. Follow any
additional AGENTS.md instructions within the directories you modify.

## 1. Engineering principles

- Preserve memory safety, automatic memory management and value semantics.
- Treat compilation speed and runtime performance as first-class concerns.
- Keep the language explicit, regular and predictable.
- Prefer simple, composable solutions with clear responsibilities.
- Make decisions based on evidence, measurements and existing behavior.
- Leave the repository easier to understand and maintain.
- Take ownership of implementation, testing, documentation and cleanup.

Investigate problems independently and choose the best solution within scope.

## 2. Understand the project

Read the relevant documentation before making architectural decisions.

- README.md — project overview, installation and usage.
- vice.md — language design, goals and roadmap.
- docs/decisions.md — established architectural decisions.
- docs/self-hosting.md — bootstrap process and freeze policy.
- docs/syntax.md — language semantics and syntax.
- docs/grammar.ebnf — formal grammar.
- docs/errors.md — diagnostic codes and conventions.

Verify documentation against the implementation when working in an area.
Correct discrepancies relevant to your task.

## 3. Repository organization

- stage1/ — active self-hosted compiler, written in Vice.
- src/ — frozen Rust bootstrap compiler.
- libs/ — bundled standard libraries.
- tests/ — permanent tests, fixtures and expected results.
- bench/ — reusable benchmarks, baselines and reviewed results.
- corpus/ — compiler performance workloads.
- examples/ — small, working examples of supported features.
- docs/ — permanent technical documentation.
- scripts/ — development, validation and installation automation.
- build/ — ignored binaries, experiments and temporary artifacts.

Use existing directories and conventions. Introduce new organization when
it provides a clear, lasting improvement. Keep the repository root minimal.

## 4. Development workflow

Use a separate branch and worktree for every change, even solo work.
From the primary checkout run `scripts/task start short-name` and enter the
printed path before editing. Reuse an assigned task worktree. See
docs/development/worktrees.md for integration, cleanup and rollback.

Inspect Git status, relevant code, tests and architectural decisions.
Identify affected components and establish a baseline for performance work.

1. Keep changes focused on the requested outcome.
2. Reuse existing functionality where appropriate.
3. Add tests alongside new behavior and bug fixes.
4. Preserve established behavior outside the intended change.
5. Keep experimental work separate from permanent source files.

Before finishing, run relevant checks, measure performance where applicable,
update affected docs and review the complete diff and Git status. Remove your
temporary artifacts and abandoned implementations.

Continue independently through routine problems and failures.

## 5. Code quality

- Give modules, functions and types clear responsibilities.
- Follow existing naming conventions and canonical formatting.
- Keep compiler phases separate with explicit interfaces.
- Extract cohesive functionality as components grow.
- Avoid unnecessary abstractions and speculative infrastructure.
- Avoid duplicating substantial logic.
- Remove obsolete code made redundant by your changes.
- Make the code readable on its own. Keep comments short and clear, usually one line.
- Explain only what a future maintainer needs to know to change the code safely,
  such as a subtle invariant or the reason for an optimization.
- Update or remove stale comments whenever you change the code they describe.
  Leave change history to Git.
- Avoid large unrelated refactors and repository-wide formatting changes.

Long functions and large modules warrant architectural review.
Use judgment when splitting cohesive implementations or generated tables.

## 6. Compiler invariants

All active compiler development happens in Vice under stage1/.

The Rust compiler in src/ and its Cargo configuration are frozen at
stage0-freeze. Follow docs/self-hosting.md for any approved baseline change.

Preserve:

- Bootstrap correctness and the required fixpoint.
- Deterministic compilation and diagnostics.
- Ownership, reference counting and lifetime correctness.
- Copy-on-write value semantics.
- Stable diagnostic identifiers and structured JSON output.
- Established language semantics and compatibility.
- Offline bootstrap capability.

Changes to language behavior must include appropriate grammar, semantic,
diagnostic and test updates where affected.

## 7. Testing and validation

Run builds and tests from the task root through scripts/task to use
this checkout's build outputs and libraries.

    scripts/task build
    scripts/task run build/vice test tests/stdlib/test_suite.vc
    scripts/task run bash scripts/conformance.sh build/vice
    scripts/task test
    scripts/task run bash scripts/compile_budget.sh --check

Run focused tests during development. Run the bootstrap gate (scripts/task test) and
compile-time budgets before completing compiler changes.

- Test successful behavior, failure cases and relevant boundaries.
- Add regression coverage for fixed bugs.
- Validate native execution when changing generated code or runtime behavior.
- Keep tests deterministic and independently executable.
- Never weaken assertions, remove meaningful coverage or conceal failures.
- Report checks that could not be completed and explain why.

Documentation-only changes require validation of affected links and examples.

## 8. Performance

Measure before optimizing. Verify correctness before comparing performance.

- Use equivalent workloads and consistent measurement conditions.
- Compare against a baseline and repeat noisy measurements.
- Investigate regressions and explain significant tradeoffs.
- Preserve established performance budgets.
- Document intentional complexity introduced for performance.
- Keep reusable benchmarks in bench/ and experiments in build/.

Run `scripts/task run python3 bench/gate.py` for local reports under
`build/reports/bench/`. Use `--record` only for intentional updates to the
tracked results in bench/. Review both reports before committing.

## 9. Documentation

Maintain documentation as part of implementation.

- Update the existing authoritative document for each affected subject.
- Keep current behavior, future plans and historical decisions distinct.
- Prefer concise technical explanations and working examples.
- Document public APIs, observable behavior and architectural reasoning.
- Remove obsolete claims and avoid duplicating information.
- Create documents only when they have lasting value.
- Keep temporary plans, session summaries and reports out of permanent docs.
- Avoid promotional language, filler and unnecessary verbosity.

Document significant architectural decisions and their consequences.
Routine implementation choices belong in the code.

## 10. Repository cleanliness and collaboration

- Preserve existing uncommitted changes and unrelated work.
- Coordinate overlapping changes and shared interfaces.
- Commit only task files on the task branch unless asked to leave edits uncommitted.
- Integrate one tested task at a time using scripts/task merge from main.
- Never overwrite, revert or clean another contributor's work.
- Keep local binaries in build/, profiles in build/profiles/, scratch programs
  in build/experiments/ and logs or reports in build/reports/.
- Avoid committing machine-specific configuration and benchmark noise.
- Do not leave accidental changes outside the task scope.

## 11. Decision authority

Independently choose algorithms, internal architecture, implementation
details, experiments, tests and relevant refactoring.

Seek maintainer direction before introducing unrequested changes to public
language semantics, API compatibility, fundamental ownership or memory safety
guarantees, the frozen bootstrap baseline, major dependencies, supported
platforms, correctness requirements or performance ceilings.

Explicitly requested changes are already authorized within their scope.
Investigate uncertainty and make a reasoned recommendation. Avoid unnecessary
approval requests for ordinary engineering decisions.

## 12. Completion

Finish when the requested behavior works, relevant checks pass, documentation
is accurate and the repository is organized.

Communicate results concisely. Include important decisions, measured
outcomes, unresolved issues and any assumptions the maintainer should know.
