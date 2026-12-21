#!/usr/bin/env bash
# Release gate: verification, runtime benchmarks, reproducibility and installer smoke test.
set -euo pipefail
cd "$(dirname "$0")/.."

./dev verify
./dev bench runtime
python3 bench/compute.py
python3 bench/scale.py

version=$(cat compiler/vice.toml | sed -n 's/^version = "\(.*\)"$/\1/p')
[[ -n "$version" ]] || { echo "release: missing compiler/vice.toml version" >&2; exit 1; }
[[ "$(build/vice --version)" == "vice $version" ]] || {
  echo "release: compiler version does not match compiler/vice.toml ($version)" >&2
  exit 1
}

home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
HOME="$home" PREFIX="$home/.vice" bash scripts/install.sh >/dev/null
[[ -x "$home/.vice/bin/vice" ]]
[[ -d "$home/.vice/libs" ]]
VICE_LIBS="$home/.vice/libs" "$home/.vice/bin/vice" run examples/stdlib_demo/src/main.vc >"$home/out"
cmp examples/stdlib_demo/expected.stdout "$home/out"
VICE_LIBS="$home/.vice/libs" "$home/.vice/bin/vice" --version >"$home/version"
[[ "$(<"$home/version")" == "vice $version" ]]
echo "release checks passed"
