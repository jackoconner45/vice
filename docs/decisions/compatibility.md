# Compatibility, deprecation and release policy

**Accepted for the v0.7 line.** Vice is pre-1.0; this policy makes changes
predictable without freezing the language prematurely. It applies to the
compiler CLI, the bundled libraries and the documented language surface.

## Compatibility

- Minor versions (`0.x`) may add syntax, builtins, library modules and
  manifest fields. Patch versions fix bugs and preserve existing successful
  programs and documented APIs.
- Breaking changes before 1.0 require a minor-version boundary and a migration
  note in [the changelog](../../CHANGELOG.md). After 1.0, breaking changes
  follow the deprecation window below.
- Diagnostic identifiers are stable and never reused. JSON diagnostics may
  gain fields; existing field names, types and ordering keep their meaning.
- Existing CLI flags, exit codes and stdout/stderr contracts stay compatible;
  new output belongs behind an explicit option or a new diagnostic/field.
- Bundled library functions documented in [the standard library
  guide](../stdlib/index.md) are covered. Implementation helpers without a
  documented promise may change, as described there.
- Compiler source stays in the frozen stage0 subset. Changing the bootstrap
  baseline follows [the self-hosting policy](../development/self-hosting.md#changing-the-baseline),
  never silently moves `stage0-freeze` and keeps offline bootstrap checks.

## Deprecation

- Prefer a warning diagnostic with a stable code and a migration note before
  removing behavior. Remove a deprecated feature no sooner than the next
  minor release, and record the removal in the changelog.
- After 1.0, keep deprecated syntax, builtins and APIs usable for at least one
  minor release while warning, then remove at a later minor boundary.
- Never reuse a removed diagnostic code for a different meaning. Document
  deprecated library APIs in the standard-library guide and changelog until
  their removal.

## Releases

A release is cut only from a clean integrated tree with matching version
metadata, changelog and docs. `compiler/vice.toml`, `Cargo.toml`,
`build/vice --version` and the changelog must name the same version.

`scripts/release_check.sh` is the release gate. It runs `./dev verify`
(which includes the bootstrap fixpoint, reproducibility check, conformance,
differential parity, documentation checks and compile budgets), the runtime
benchmark gate, the informational compute-throughput and large-map scaling
reports, and an isolated installer smoke test against the documented
standard-library demo. Release notes must distinguish shipped behavior from
[roadmap](../../ROADMAP.md) proposals and deferred work.

The supported release archive is a `vice-linux-x86_64.tar.gz` containing
either `vice` or `bin/vice` and a top-level `libs/` directory; the installer
accepts either layout. Do not publish an archive whose installed binary fails
the release check.
