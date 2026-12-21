# Changelog

## Unreleased

- `vice create NAME` generates a project with a manifest and a runnable entry file.
- Concurrent builds, runs and tests use private temporary directories under
  `TMPDIR` or `/tmp`. The compiler no longer writes a sibling `.vobj` cache.
- Contributors can run the same [validation commands](docs/development/validation.md)
  locally and in CI using `./dev`.

## v0.6.0

The [v0.6.0 tag](https://github.com/jackoconner45/vice/tree/v0.6.0) includes
the self-hosted Linux x86-64 compiler, shell installer, ten bundled libraries
and manifest dependency checks. Programs can use generic functions, traits,
closures, pattern matching and copy-on-write collections. The CLI provides
native builds, execution, type checking, formatting, test discovery and
JSON diagnostics.
