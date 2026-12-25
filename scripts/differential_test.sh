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
is_stage1_only() { [[ $(basename "$1") == v07_* ]]; }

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
compare_invocation "usage (run no file)" run
compare_invocation "usage (check a b)" check a b

# Missing file contract: exit 2 and both diagnostics mention `cannot read`
# (stage0 reports the Rust io::Error detail; stage1 reports the stdlib I/O error).
"$A" check /definitely/not/a/file.vc >"$work/a.out" 2>"$work/a.err"; arc=$?
"$B" check /definitely/not/a/file.vc >"$work/b.out" 2>"$work/b.err"; brc=$?
if [[ $arc -eq 2 && $brc -eq 2 && ! -s "$work/a.out" && ! -s "$work/b.out" ]] && grep -q "cannot read" "$work/a.err" && grep -q "cannot read" "$work/b.err"; then
  ok
else
  bad "missing file contract (exit $arc vs $brc)"
fi

# --- Check parity on all sources --------------------------------------------
sources=(hello.vc bench/corpus/main.vc examples/v02_syntax.vc)
for vc in tests/language/pass/*.vc tests/diagnostics/errors/*.vc tests/runtime/check_ok/*.vc; do
  if is_stage1_only "$vc"; then continue; fi
  sources+=("$vc")
done
for vc in "${sources[@]}"; do
  compare_invocation "check $vc" check "$vc"
  compare_invocation "--json check $vc" --json check "$vc"
done
for vc in tests/diagnostics/warnings/*.vc; do
  compare_invocation "check $vc" check "$vc"
  compare_invocation "--json check $vc" --json check "$vc"
done
for vc in tests/compiler/modules/ok/main.vc tests/compiler/modules/cycle/cyc.vc tests/compiler/modules/missing/missing.vc tests/compiler/modules/badname/badname.vc; do
  compare_invocation "check $vc" check "$vc"
  compare_invocation "--json check $vc" --json check "$vc"
done

# --- Run parity --------------------------------------------------------------
runs=(hello.vc bench/corpus/main.vc examples/v02_syntax.vc tests/compiler/modules/ok/main.vc)
for vc in tests/language/pass/*.vc tests/runtime/check_ok/*.vc; do
  if is_stage1_only "$vc"; then continue; fi
  runs+=("$vc")
done
for vc in "${runs[@]}"; do
  compare_invocation "run $vc" run "$vc"
done
for vc in tests/runtime/check_ok/*.vc; do
  compare_invocation "--json run $vc" --json run "$vc"
done
compare_invocation "--json run json_runtime" --json run tests/compiler/cli/json_runtime.vc
compare_invocation "test test_suite.vc" test tests/compiler/test_suite.vc
compare_invocation "test test_order.vc" test tests/compiler/cli/test_order.vc
compare_invocation "test test_fail.vc" test tests/compiler/cli/test_fail.vc
compare_invocation "test test_sig.vc" test tests/compiler/cli/test_sig.vc
compare_invocation "test reach_test.vc" test tests/compiler/cli/reach_test.vc
export VICE_TEST_VAR=world
compare_invocation "run args_env.vc" run tests/compiler/cli/args_env.vc hello
unset VICE_TEST_VAR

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
for vc in hello.vc tests/language/pass/*.vc tests/diagnostics/errors/*.vc tests/diagnostics/warnings/*.vc tests/compiler/cli/fmt_comments.vc examples/v02_syntax.vc; do
  if is_stage1_only "$vc"; then continue; fi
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
compare_build_run "bench/corpus/main.vc" bench/corpus/main.vc
compare_build_run "examples/v02_syntax.vc" examples/v02_syntax.vc
compare_build_run "dead_roots.vc" tests/compiler/cli/dead_roots.vc

# --- Build failure parity: missing output parent ------------------------------
missing_out="$work/missing-parent/sub/prog"
"$A" build hello.vc -o "$missing_out" >"$work/a.out" 2>"$work/a.err"; arc=$?
rm -rf "$work/missing-parent"
"$B" build hello.vc -o "$missing_out" >"$work/b.out" 2>"$work/b.err"; brc=$?
if [[ $arc -ne $brc ]]; then
  bad "build missing output parent: exit $arc vs $brc"
elif ! cmp -s "$work/a.out" "$work/b.out" || ! cmp -s "$work/a.err" "$work/b.err"; then
  bad "build missing output parent: output differs"
  diff -u "$work/a.err" "$work/b.err" >&2 || true
else
  ok
fi
rm -rf "$work/missing-parent"

# --- Manifest project parity --------------------------------------------------
manifest_transcript() { # compiler outdir outfile
  local compiler=$1 dir=$2 outfile=$3
  cp -R tests/integration/manifest_project "$dir"
  {
    (cd "$dir" && "$compiler" check); echo "check rc=$?"
    (cd "$dir" && "$compiler" run); echo "run rc=$?"
    (cd "$dir" && "$compiler" test); echo "test rc=$?"
    (cd "$dir" && "$compiler" build); echo "build rc=$?"
    (cd "$dir" && ./demo); echo "binary rc=$?"
    (cd "$dir" && "$compiler" fmt --check); echo "fmt rc=$?"
  } >"$outfile" 2>&1
}
manifest_transcript "$A" "$work/manifest-a" "$work/manifest.a.out"
manifest_transcript "$B" "$work/manifest-b" "$work/manifest.b.out"
if cmp -s "$work/manifest.a.out" "$work/manifest.b.out"; then
  ok
else
  bad "manifest project parity"
  diff -u "$work/manifest.a.out" "$work/manifest.b.out" >&2 || true
fi

echo "differential: $pass passed, $fail failed"
if [[ $fail -ne 0 ]]; then exit 1; fi
