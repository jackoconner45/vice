#!/usr/bin/env bash
# Differential parity check between two vice compilers (stage0 oracle vs stage1).
# usage: scripts/differential_test.sh <vice-a> <vice-b>
set -uo pipefail
cd "$(dirname "$0")/.."

A=${1:?usage: $0 <vice-a> <vice-b>}
B=${2:?usage: $0 <vice-a> <vice-b>}
for v in "$A" "$B"; do
  if [[ ! -x "$v" ]]; then echo "differential: not executable: $v" >&2; exit 2; fi
done
A=$(cd "$(dirname "$A")" && pwd)/$(basename "$A")
B=$(cd "$(dirname "$B")" && pwd)/$(basename "$B")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

pass=0
fail=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }

# compare_invocation <label> <args...>
# Runs both compilers with identical args from repo root; compares rc/stdout/stderr.
compare_invocation() {
  local label=$1; shift
  "$A" "$@" >"$work/a.out" 2>"$work/a.err"; local arc=$?
  "$B" "$@" >"$work/b.out" 2>"$work/b.err"; local brc=$?
  local mismatch=""
  if [[ $arc -ne $brc ]]; then
    mismatch="exit $arc vs $brc"
  elif ! cmp -s "$work/a.out" "$work/b.out"; then
    mismatch="stdout differs"
  elif ! cmp -s "$work/a.err" "$work/b.err"; then
    mismatch="stderr differs"
  fi
  if [[ -n "$mismatch" ]]; then
    bad "$label: $mismatch"
    diff -u "$work/a.out" "$work/b.out" >&2 || true
    diff -u "$work/a.err" "$work/b.err" >&2 || true
  else
    ok
  fi
}

compare_invocation "--version" --version
compare_invocation "usage (no args)"
compare_invocation "usage (bad command)" nope

# --- Check parity on all sources --------------------------------------------
sources=(hello.vc corpus/main.vc examples/v02_syntax.vc)
for vc in tests/golden/pass/*.vc tests/golden/errors/*.vc tests/golden/check_ok/*.vc; do
  sources+=("$vc")
done
for vc in "${sources[@]}"; do
  compare_invocation "check $vc" check "$vc"
  compare_invocation "--json check $vc" --json check "$vc"
done

# --- Run parity --------------------------------------------------------------
runs=(hello.vc corpus/main.vc examples/v02_syntax.vc)
for vc in tests/golden/pass/*.vc tests/golden/check_ok/*.vc; do
  runs+=("$vc")
done
for vc in "${runs[@]}"; do
  compare_invocation "run $vc" run "$vc"
done
compare_invocation "test test_suite.vc" test tests/golden/test_suite.vc

# --- Format parity (on per-compiler copies) ---------------------------------
format_pair() { # relative source path
  local src=$1
  local base; base=$(basename "$src")
  mkdir -p "$work/a" "$work/b"
  cp "$src" "$work/a/$base"
  cp "$src" "$work/b/$base"
  (cd "$work/a" && "$A" fmt "$base") >"$work/a.out" 2>"$work/a.err"; local arc=$?
  (cd "$work/b" && "$B" fmt "$base") >"$work/b.out" 2>"$work/b.err"; local brc=$?
  if [[ $arc -ne $brc ]] || ! cmp -s "$work/a.out" "$work/b.out" || ! cmp -s "$work/a.err" "$work/b.err" || ! cmp -s "$work/a/$base" "$work/b/$base"; then
    bad "fmt $src parity"
    diff -u "$work/a/$base" "$work/b/$base" >&2 || true
  else
    ok
  fi
}
for vc in hello.vc tests/golden/pass/*.vc tests/golden/errors/*.vc examples/v02_syntax.vc; do
  format_pair "$vc"
done

# --- Build and execute parity ------------------------------------------------
compare_build_run() { # label source
  local label=$1 src=$2
  "$A" build "$src" -o "$work/a.bin" >"$work/a.out" 2>"$work/a.err"; local arc=$?
  "$B" build "$src" -o "$work/b.bin" >"$work/b.out" 2>"$work/b.err"; local brc=$?
  if [[ $arc -ne $brc ]]; then bad "build $label: exit $arc vs $brc"; return; fi
  if [[ $arc -ne 0 ]]; then
    if cmp -s "$work/a.err" "$work/b.err"; then ok; else bad "build $label: stderr differs"; fi
    return
  fi
  "$work/a.bin" >"$work/a.runout" 2>"$work/a.runerr"; arc=$?
  "$work/b.bin" >"$work/b.runout" 2>"$work/b.runerr"; brc=$?
  if [[ $arc -ne $brc ]] || ! cmp -s "$work/a.runout" "$work/b.runout" || ! cmp -s "$work/a.runerr" "$work/b.runerr"; then
    bad "built binary $label behavior differs"
    diff -u "$work/a.runout" "$work/b.runout" >&2 || true
  else
    ok
  fi
}
compare_build_run "hello.vc" hello.vc
compare_build_run "corpus/main.vc" corpus/main.vc
compare_build_run "examples/v02_syntax.vc" examples/v02_syntax.vc

echo "differential: $pass passed, $fail failed"
if [[ $fail -ne 0 ]]; then exit 1; fi
