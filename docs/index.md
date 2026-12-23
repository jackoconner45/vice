# Vice documentation

Start with the [quick start](../README.md) or [install and use the CLI](cli.md).
These pages describe the current checkout. See the [changelog](../CHANGELOG.md)
for release boundaries and the [roadmap](../ROADMAP.md) for proposed work.

## Write programs

- [Language reference](language/reference.md) and [grammar](language/grammar.ebnf)
- [Diagnostics and error codes](language/errors.md)
- [Agent ergonomics proposals](language/agent-ergonomics.md)
- [Standard library](stdlib/index.md) and [example projects](../examples/)

## Trace a feature

| Question | Implementation | Evidence |
|---|---|---|
| What syntax is accepted? | [Parser](../compiler/src/parser.vc) and [checker](../compiler/src/checker.vc) | [Valid programs](../tests/language/pass/) and [errors](../tests/diagnostics/errors/) |
| Where does native code come from? | [Compiler architecture](architecture/compiler.md) and [native ABI](architecture/native-abi.md) | [Bootstrap chain](development/self-hosting.md) |
| What does a library function do? | [Library sources](../libs/) | [Library tests](../tests/stdlib/test_suite.vc) |
| What does compilation cost? | [Validation](development/validation.md) | [Compiler baseline](../bench/results/COMPILER.md) and [trends](../bench/results/TRENDS.md) |
| Why was a design chosen? | [Decision records](decisions/index.md) | [Historical research](history/research.md) and [benchmark results](../bench/results/RESULTS.md) |

## Develop Vice

Follow the [contribution rules](../AGENTS.md). Use [one worktree per task](development/worktrees.md),
choose [validation commands](development/validation.md), and consult the
[debugging, measurement and release guide](development/maintenance.md) when
investigating a failure or preparing a release. Release and compatibility
rules live in the [compatibility policy](decisions/compatibility.md).
