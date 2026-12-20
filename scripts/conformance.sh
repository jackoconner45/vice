#!/usr/bin/env bash
# Run the repo's golden/CLI/corpus conformance suite against one vice binary.
# usage: scripts/conformance.sh <vice-binary>
set -uo pipefail
cd "$(dirname "$0")/.."

VICE=${1:?usage: $0 <vice-binary>}
if [[ ! -x "$VICE" ]]; then
  echo "conformance: not executable: $VICE" >&2
  exit 2
fi
VICE=$(cd "$(dirname "$VICE")" && pwd)/$(basename "$VICE")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

pass=0
fail=0
ok() { pass=$((pass + 1)); }
bad() { echo "FAIL: $*" >&2; fail=$((fail + 1)); }

# --- CLI basics -------------------------------------------------------------
"$VICE" --version >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && "$(<"$work/out")" == "vice 0.6.0" && ! -s "$work/err" ]]; then
  ok
else
  bad "--version (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"
fi

for args in "" "nope" "run" "check a b"; do
  # shellcheck disable=SC2086
  "$VICE" $args >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -eq 2 ]] && grep -q "usage:" "$work/err"; then ok; else bad "usage check '${args}' (rc=$rc)"; fi
done

"$VICE" check /definitely/not/a/file.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 ]] && grep -q "cannot read" "$work/err"; then ok; else bad "missing file exit 2"; fi

# --- Golden pass cases ------------------------------------------------------
for vc in tests/golden/pass/*.vc; do
  base=$(basename "$vc")
  "$VICE" run "$vc" >"$work/$base.out" 2>"$work/$base.err"; rc=$?
  if [[ $rc -ne 0 ]]; then bad "run $vc exit $rc: $(<"$work/$base.err")"; continue; fi
  if ! cmp -s "$work/$base.out" "${vc%.vc}.stdout"; then bad "run $vc stdout mismatch"; continue; fi
  if [[ -s "$work/$base.err" ]]; then bad "run $vc stderr not empty"; continue; fi
  ok
done

# --- Golden error cases -----------------------------------------------------
for vc in tests/golden/errors/*.vc; do
  base=$(basename "$vc")
  "$VICE" check "$vc" >"$work/$base.out" 2>"$work/$base.err"; rc=$?
  if [[ $rc -ne 1 ]]; then bad "check $vc exit $rc (want 1)"; continue; fi
  if [[ -s "$work/$base.out" ]]; then bad "check $vc wrote to stdout"; continue; fi
  sed -n 's/^\(error\|warning\)\[\(E[0-9][0-9]*\)\].*/\2/p' "$work/$base.err" >"$work/$base.codes"
  if ! diff -u "${vc%.vc}.codes" "$work/$base.codes" >&2; then bad "check $vc codes mismatch"; continue; fi
  if [[ -f "${vc%.vc}.json" ]]; then
    "$VICE" --json check "$vc" >"$work/$base.jout" 2>"$work/$base.jerr"; jrc=$?
    if [[ $jrc -ne 1 ]]; then bad "--json check $vc exit $jrc (want 1)"; continue; fi
    if [[ -s "$work/$base.jout" ]]; then bad "--json check $vc wrote to stdout"; continue; fi
    if [[ "$(<"${vc%.vc}.json")" != "$(<"$work/$base.jerr")" ]]; then
      bad "--json check $vc output mismatch"
      diff -u "${vc%.vc}.json" "$work/$base.jerr" >&2 || true
      continue
    fi
  fi
  ok
done

# --- check_ok must typecheck and must not run main --------------------------
for vc in tests/golden/check_ok/*.vc; do
  "$VICE" check "$vc" >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -ne 0 || -s "$work/out" || -s "$work/err" ]]; then bad "check $vc should be silent success"; continue; fi
  "$VICE" run "$vc" >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -eq 0 ]]; then bad "run $vc should fail at runtime"; continue; fi
  ok
done

# --- Test runner ------------------------------------------------------------
"$VICE" test tests/golden/test_suite.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]]; then ok; else bad "test test_suite.vc exit $rc: $(<"$work/err")"; fi

# --- Corpus ----------------------------------------------------------------
"$VICE" check corpus/main.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]]; then ok; else bad "check corpus/main.vc exit $rc: $(<"$work/err")"; fi
"$VICE" build corpus/main.vc -o "$work/corpus-bin" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/corpus-bin" ]]; then
  "$work/corpus-bin" >"$work/corpus.out" 2>"$work/corpus.err"; rc=$?
  if [[ $rc -eq 0 ]]; then ok; else bad "corpus binary run exit $rc"; fi
else
  bad "build corpus/main.vc exit $rc: $(<"$work/err")"
fi

# --- Misc programs ----------------------------------------------------------
"$VICE" run hello.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && "$(<"$work/out")" == "Hello, Vice!" && ! -s "$work/err" ]]; then ok; else bad "run hello.vc"; fi

"$VICE" run examples/v02_syntax.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && "$(<"$work/out")" == $'3:true\n6\nx' && ! -s "$work/err" ]]; then ok; else bad "run examples/v02_syntax.vc (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi

# --- CLI build/run/stdout/JSON behavior -------------------------------------
cat >"$work/prog.vc" <<'EOF'
fn main() { print("built"); }
EOF
"$VICE" build "$work/prog.vc" -o "$work/prog" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/prog" && "$("$work/prog")" == "built" ]]; then ok; else bad "build native executable"; fi

cat >"$work/rt.vc" <<'EOF'
fn main() { print("hello"); print(1 / 0); }
EOF
"$VICE" --json run "$work/rt.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && "$(<"$work/out")" == "hello" ]] && grep -q '"code":"E0601"' "$work/err" && [[ $(wc -l <"$work/err") -eq 1 ]]; then
  ok
else
  bad "--json runtime error contract"
fi

# --- Formatting -------------------------------------------------------------
"$VICE" fmt --check hello.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]]; then ok; else bad "fmt --check hello.vc exit $rc"; fi
cp examples/v02_syntax.vc "$work/fmt.vc"
"$VICE" fmt "$work/fmt.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]]; then
  cp "$work/fmt.vc" "$work/fmt.once.vc"
  "$VICE" fmt "$work/fmt.vc" >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -eq 0 ]] && cmp -s "$work/fmt.vc" "$work/fmt.once.vc"; then ok; else bad "fmt not idempotent"; fi
else
  bad "fmt examples/v02_syntax.vc exit $rc"
fi

# --- Manifest-aware commands ------------------------------------------------
mkdir -p "$work/proj/src"
cat >"$work/proj/vice.toml" <<'EOF'
name = "demo"
version = "0.1.0"
EOF
cat >"$work/proj/src/main.vc" <<'EOF'
fn test_one() {
    assert_eq(1 + 1, 2, "one");
}
fn main() {
    print("proj");
}
EOF
(
  cd "$work/proj" || exit 1
  "$VICE" check >"$work/out" 2>"$work/err" && [[ ! -s "$work/err" ]] || exit 1
  "$VICE" run >"$work/out" 2>"$work/err" && [[ "$(<"$work/out")" == "proj" ]] || exit 1
  "$VICE" test >"$work/out" 2>"$work/err" || exit 1
  "$VICE" fmt --check >"$work/out" 2>"$work/err" || exit 1
)
if [[ $? -eq 0 ]]; then ok; else bad "manifest-aware check/run/test/fmt"; fi

echo "conformance: $pass passed, $fail failed"
if [[ $fail -ne 0 ]]; then exit 1; fi
