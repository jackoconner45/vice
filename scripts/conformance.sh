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
repo_libs="$PWD/libs"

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
for vc in tests/language/pass/*.vc; do
  base=$(basename "$vc")
  "$VICE" run "$vc" >"$work/$base.out" 2>"$work/$base.err"; rc=$?
  if [[ $rc -ne 0 ]]; then bad "run $vc exit $rc: $(<"$work/$base.err")"; continue; fi
  if ! cmp -s "$work/$base.out" "${vc%.vc}.stdout"; then bad "run $vc stdout mismatch"; continue; fi
  if [[ -s "$work/$base.err" ]]; then bad "run $vc stderr not empty"; continue; fi
  ok
done

# --- Golden error cases -----------------------------------------------------
for vc in tests/diagnostics/errors/*.vc; do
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
for vc in tests/runtime/check_ok/*.vc; do
  "$VICE" check "$vc" >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -ne 0 || -s "$work/out" || -s "$work/err" ]]; then bad "check $vc should be silent success"; continue; fi
  "$VICE" run "$vc" >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -eq 0 ]]; then bad "run $vc should fail at runtime"; continue; fi
  if [[ -f "${vc%.vc}.code" ]]; then
    code=$(<"${vc%.vc}.code")
    "$VICE" --json run "$vc" >"$work/out" 2>"$work/err"; rc=$?
    if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -q "\"code\":\"$code\"" "$work/err" && [[ $(wc -l <"$work/err") -eq 1 ]]; then
      ok
    else
      bad "--json run $vc expected $code (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"
    fi
  else
    ok
  fi
done

# --- Warnings (exit 0, JSON snapshot) ---------------------------------------
for vc in tests/diagnostics/warnings/*.vc; do
  base=$(basename "$vc")
  "$VICE" --json check "$vc" >"$work/$base.out" 2>"$work/$base.err"; rc=$?
  if [[ $rc -ne 0 || -s "$work/$base.out" ]]; then bad "--json check $vc should exit 0 silently on stdout"; continue; fi
  if ! cmp -s "${vc%.vc}.json" "$work/$base.err"; then
    bad "--json check $vc warning snapshot mismatch"
    diff -u "${vc%.vc}.json" "$work/$base.err" >&2 || true
    continue
  fi
  ok
done

# --- Modules ----------------------------------------------------------------
"$VICE" check tests/compiler/modules/ok/main.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/out" && ! -s "$work/err" ]]; then ok; else bad "check module ok project"; fi
"$VICE" run tests/compiler/modules/ok/main.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && cmp -s "$work/out" tests/compiler/modules/ok/main.stdout; then ok; else bad "run module ok project"; fi
for vc in tests/compiler/modules/cycle/cyc.vc tests/compiler/modules/missing/missing.vc tests/compiler/modules/badname/badname.vc; do
  base=$(basename "$vc")
  "$VICE" check "$vc" >"$work/$base.out" 2>"$work/$base.err"; rc=$?
  if [[ $rc -ne 1 || -s "$work/$base.out" ]]; then bad "check $vc exit $rc (want 1)"; continue; fi
  sed -n 's/^\(error\|warning\)\[\(E[0-9][0-9]*\)\].*/\2/p' "$work/$base.err" >"$work/$base.codes"
  if ! diff -u "${vc%.vc}.codes" "$work/$base.codes" >&2; then bad "check $vc codes mismatch"; continue; fi
  ok
done

# --- Whole-project checking -------------------------------------------------
"$VICE" check tests/compiler/cli/check_all.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/out" && ! -s "$work/err" ]]; then ok; else bad "check skips unreachable bodies by default"; fi
"$VICE" check --all tests/compiler/cli/check_all.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -q "E0306" "$work/err"; then ok; else bad "check --all reports unreachable body errors (rc=$rc)"; fi
"$VICE" --json check --all tests/compiler/cli/check_all.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]] && grep -qF '"code":"E0306"' "$work/err"; then ok; else bad "check --all json error"; fi
"$VICE" check tests/diagnostics/warnings/unreachable.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]] && grep -q "E0313" "$work/err"; then ok; else bad "check accepts warnings (rc=$rc)"; fi
"$VICE" check --deny-warnings tests/diagnostics/warnings/unreachable.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]] && grep -q "E0313" "$work/err"; then ok; else bad "check --deny-warnings fails on warnings (rc=$rc)"; fi

# --- Todo holes -------------------------------------------------------------
"$VICE" check tests/compiler/cli/todo_hole.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/out" ]] && grep -q 'E0413.*choose a name' "$work/err"; then ok; else bad "todo hole warns during check (rc=$rc)"; fi
"$VICE" check --all tests/compiler/cli/todo_hole.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && $(grep -c "E0413" "$work/err") -eq 2 ]]; then ok; else bad "check --all reports every todo hole (rc=$rc)"; fi
"$VICE" --json check tests/compiler/cli/todo_hole.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]] && grep -qF '"severity":"warning"' "$work/err" && grep -qF '"code":"E0413"' "$work/err"; then ok; else bad "todo hole json warning"; fi
"$VICE" check --deny-warnings tests/compiler/cli/todo_hole.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]] && grep -q "E0413" "$work/err"; then ok; else bad "todo hole fails --deny-warnings (rc=$rc)"; fi
"$VICE" build tests/compiler/cli/todo_hole.vc -o "$work/todobin" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -e "$work/todobin" ]] && grep -q "E0413" "$work/err"; then ok; else bad "build rejects todo holes (rc=$rc)"; fi

# --- Parameter effects -------------------------------------------------------
for case in "param_borrow_retain E0205" "param_borrow_capture E0205" "param_inout_arg E0205" "param_closure_effect E0114"; do
  name=${case%% *}; code=${case##* }
  "$VICE" --json check "tests/compiler/cli/$name.vc" >"$work/out" 2>"$work/err"; rc=$?
  if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -qF "\"code\":\"$code\"" "$work/err"; then ok; else bad "parameter effect $name (rc=$rc err=$(<"$work/err"))"; fi
done

# --- Documentation index -----------------------------------------------------
"$VICE" doc tests/compiler/cli/doc_sample.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && grep -q "struct Point { x: i64, y: i64 }" "$work/out" && grep -q "fn id<T>(x: T) -> T" "$work/out"; then ok; else bad "doc text listing (rc=$rc)"; fi
"$VICE" doc --json tests/compiler/cli/doc_sample.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] \
    && grep -qF '"schema":1' "$work/out" \
    && grep -qF '"kind":"struct"' "$work/out" \
    && grep -qF '"name":"Point"' "$work/out" \
    && grep -qF '"fields":[{"name":"x","type":"i64"}' "$work/out" \
    && grep -qF '"kind":"enum"' "$work/out" \
    && grep -qF '"kind":"trait"' "$work/out" \
    && grep -qF '"kind":"impl"' "$work/out" \
    && grep -qF '"type_params":["T"]' "$work/out"; then ok; else bad "doc json declarations"; fi
"$VICE" --json doc tests/compiler/modules/ok/main.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]] && grep -qF '"name":"util"' "$work/out" && grep -qF '"name":"clamp"' "$work/out"; then ok; else bad "doc json modules"; fi
"$VICE" doc tests/compiler/cli/no_such_file.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 && ! -s "$work/out" ]]; then ok; else bad "doc missing file exits 2 (rc=$rc)"; fi

# --- Versioned diagnostics and explain --------------------------------------
"$VICE" --json=1 check tests/diagnostics/errors/type_error.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]] && cmp -s "$work/err" tests/compiler/cli/schema1_error.json; then ok; else bad "json schema 1 check (rc=$rc)"; fi
"$VICE" --json check tests/diagnostics/errors/type_error.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]] && ! grep -qF '"schema"' "$work/err"; then ok; else bad "legacy json keeps no schema field"; fi
"$VICE" --json=1 run tests/runtime/check_ok/div_zero.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]] && grep -qF '{"schema":1,' "$work/err" && [[ ! -s "$work/out" ]]; then ok; else bad "json schema 1 runtime error (rc=$rc)"; fi
"$VICE" --json=2 check hello.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 ]]; then ok; else bad "unknown json schema version exits 2 (rc=$rc)"; fi
"$VICE" explain E0204 >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && grep -q "E0204:" "$work/out" && grep -q "errors.md#names-and-calls" "$work/out"; then ok; else bad "explain text (rc=$rc)"; fi
"$VICE" explain --json e0413 >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]] && grep -qF '"schema":1' "$work/out" && grep -qF '"code":"E0413"' "$work/out" && grep -qF '"docs":"docs/language/errors.md#expressions"' "$work/out"; then ok; else bad "explain json"; fi
"$VICE" explain NOPE >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 && ! -s "$work/out" ]] && grep -q "unknown diagnostic code" "$work/err"; then ok; else bad "explain unknown code exits 2 (rc=$rc)"; fi

# --- Test runner ------------------------------------------------------------
"$VICE" test tests/compiler/test_suite.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]]; then ok; else bad "test test_suite.vc exit $rc: $(<"$work/err")"; fi
"$VICE" test tests/compiler/cli/test_order.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && cmp -s "$work/out" tests/compiler/cli/test_order.stdout; then ok; else bad "test runner order/output"; fi
"$VICE" test tests/compiler/cli/test_fail.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -q "E0703" "$work/err"; then ok; else bad "test runner failure contract"; fi
"$VICE" test tests/compiler/cli/test_sig.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -q "E0106" "$work/err"; then ok; else bad "test runner signature contract"; fi
"$VICE" test tests/compiler/cli/reach_test.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && cmp -s "$work/out" tests/compiler/cli/reach_test.stdout; then ok; else bad "test roots skip main"; fi
VICE_LIBS="$repo_libs" "$VICE" test compiler/src/main.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && grep -q "8 tests passed" "$work/out"; then ok; else bad "compiler IR verifier tests (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" test --json tests/compiler/cli/test_order.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert d["schema"]==1 and [t["name"] for t in d["tests"]]==["test_first","test_second"] and all(t["status"]=="passed" and t["duration_ms"]>=0 and t["stdout"]=="" and t["stderr"]=="" for t in d["tests"]) and d["passed"]==2 and d["failed"]==0' "$work/out"; then ok; else bad "test --json result contract (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" test --json tests/compiler/cli/test_json.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert [(t["name"],t["status"],t["stdout"],t["stderr"]) for t in d["tests"]]==[("test_stdout","passed","captured out\n",""),("test_stderr","passed","","captured err\n")] and d["passed"]==2 and d["failed"]==0' "$work/out"; then ok; else bad "test --json captured output contract (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" test --json tests/compiler/cli/test_fail.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/err" ]] && python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); t=d["tests"][0]; assert d["passed"]==0 and d["failed"]==1 and t["name"]=="test_bad" and t["status"]=="failed" and "E0703" in t["stderr"]' "$work/out"; then ok; else bad "test --json failure contract (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" test --json tests/compiler/cli/test_sig.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -qF '"schema":1' "$work/err" && grep -qF '"code":"E0106"' "$work/err"; then ok; else bad "test --json diagnostics contract (rc=$rc err=$(<"$work/err"))"; fi

# --- Corpus ----------------------------------------------------------------
"$VICE" check bench/corpus/main.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]]; then ok; else bad "check bench/corpus/main.vc exit $rc: $(<"$work/err")"; fi
"$VICE" build bench/corpus/main.vc -o "$work/corpus-bin" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/corpus-bin" ]]; then
  "$work/corpus-bin" >"$work/corpus.out" 2>"$work/corpus.err"; rc=$?
  if [[ $rc -eq 0 ]]; then ok; else bad "corpus binary run exit $rc"; fi
else
  bad "build bench/corpus/main.vc exit $rc: $(<"$work/err")"
fi

# --- vice create ------------------------------------------------------------
rm -rf "$work/create-parent"
mkdir -p "$work/create-parent"
(
  cd "$work/create-parent" || exit 1
  "$VICE" create demo >"$work/out" 2>"$work/err" || exit 1
  [[ -f demo/vice.toml && -f demo/src/main.vc ]] || exit 1
  cd demo || exit 1
  "$VICE" check >"$work/out" 2>"$work/err" || exit 1
  "$VICE" run >"$work/out" 2>"$work/err" || exit 1
  [[ "$(<"$work/out")" == "Hello, Vice!" ]] || exit 1
  "$VICE" build >"$work/out" 2>"$work/err" || exit 1
  [[ -x ./demo && "$(./demo)" == "Hello, Vice!" ]] || exit 1
)
if [[ $? -eq 0 ]]; then ok; else bad "vice create project"; fi
(cd "$work/create-parent" && "$VICE" create demo) >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 ]]; then ok; else bad "vice create existing dir exit $rc (want 2)"; fi
(cd "$work/create-parent" && "$VICE" create "bad/name") >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 ]]; then ok; else bad "vice create invalid name exit $rc (want 2)"; fi

# --- Misc programs ----------------------------------------------------------
"$VICE" run hello.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && "$(<"$work/out")" == "Hello, Vice!" && ! -s "$work/err" ]]; then ok; else bad "run hello.vc"; fi

# --- Regression pass cases --------------------------------------------------
for vc in tests/regression/*.vc; do
  base=$(basename "$vc")
  VICE_VERIFY_IR=1 VICE_LIBS="$repo_libs" "$VICE" run "$vc" >"$work/$base.out" 2>"$work/$base.err"; rc=$?
  if [[ $rc -ne 0 ]]; then bad "run $vc exit $rc: $(<"$work/$base.err")"; continue; fi
  if ! cmp -s "$work/$base.out" "${vc%.vc}.stdout"; then bad "run $vc stdout mismatch"; continue; fi
  if [[ -s "$work/$base.err" ]]; then bad "run $vc stderr not empty"; continue; fi
  ok
done

"$VICE" run examples/v02_syntax.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && "$(<"$work/out")" == $'3:true\n6\nx' && ! -s "$work/err" ]]; then ok; else bad "run examples/v02_syntax.vc (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi

# --- CLI build/run/stdout/JSON behavior -------------------------------------
cat >"$work/prog.vc" <<'EOF'
fn main() { print("built"); }
EOF
"$VICE" build "$work/prog.vc" -o "$work/prog" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/prog" && "$("$work/prog")" == "built" ]]; then ok; else bad "build native executable"; fi
"$VICE" build hello.vc -o "$work/emit-asm" --emit=asm >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/emit-asm" && -s "$work/emit-asm.s" && ! -e "$work/emit-asm.ir" ]] && grep -qF '.globl main' "$work/emit-asm.s"; then ok; else bad "build --emit=asm (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" build hello.vc -o "$work/emit-ir" --emit=ir >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/emit-ir" && -s "$work/emit-ir.ir" && ! -e "$work/emit-ir.s" ]] && grep -qF 'ir 1' "$work/emit-ir.ir" && grep -qF 'fn main()' "$work/emit-ir.ir" && grep -qF 'const_str "Hello, Vice!"' "$work/emit-ir.ir"; then ok; else bad "build --emit=ir (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" build hello.vc --emit=asm -o "$work/emit-both" --emit=ir >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/emit-both" && -s "$work/emit-both.s" && -s "$work/emit-both.ir" ]]; then ok; else bad "build repeated --emit flags (rc=$rc err=$(<"$work/err"))"; fi
"$VICE" build hello.vc -o "$work/emit-bad" --emit=code >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 && ! -e "$work/emit-bad" ]]; then ok; else bad "build invalid --emit exits 2 (rc=$rc)"; fi
rm -rf "$work/benchfake"
mkdir -p "$work/benchfake/bench"
cat >"$work/benchfake/bench/gate.py" <<'PY'
import json, os, sys
print(json.dumps({"schema": 1, "environment": {"vice": os.environ.get("VICE", "")}, "args": sys.argv[1:], "workloads": {"sample": {"wall_ratio": 0.5}}}))
PY
(cd "$work/benchfake" && "$VICE" bench --json) >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert d["schema"]==1 and d["args"]==["--json"] and d["environment"]["vice"]==sys.argv[2] and "sample" in d["workloads"]' "$work/out" "$VICE"; then ok; else bad "bench --json dispatch (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi
(cd "$work" && "$VICE" bench --json) >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 && ! -s "$work/out" ]] && grep -q 'checkout benchmark harness' "$work/err"; then ok; else bad "bench missing harness exits 2 (rc=$rc)"; fi

# Missing output parent must fail like stage0 and must not create directories.
missing_parent="$work/missing-parent"
"$VICE" build "$work/prog.vc" -o "$missing_parent/sub/prog" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 2 ]] && grep -q "linker failed" "$work/err" && [[ ! -e "$missing_parent" ]]; then
  ok
else
  bad "build missing output parent (rc=$rc err=$(<"$work/err"))"
fi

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
cp tests/compiler/cli/fmt_comments.vc "$work/fmtc.vc"
"$VICE" fmt "$work/fmtc.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]] && grep -q '// hello' "$work/fmtc.vc" && grep -q '/\* c \*/' "$work/fmtc.vc"; then ok; else bad "fmt preserves comments"; fi
cp "$work/fmtc.vc" "$work/fmtc.once.vc"
"$VICE" fmt "$work/fmtc.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]] && cmp -s "$work/fmtc.vc" "$work/fmtc.once.vc"; then ok; else bad "fmt comments idempotence"; fi
"$VICE" fmt --check "$work/fmtc.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 ]]; then ok; else bad "fmt --check formatted file"; fi
"$VICE" fmt --check tests/compiler/cli/fmt_comments.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 ]]; then ok; else bad "fmt --check unformatted file exit $rc (want 1)"; fi
stage1_fmt_ok=1
for vc in compiler/src/*.vc; do
  if ! "$VICE" fmt --check "$vc" >"$work/out" 2>"$work/err"; then
    stage1_fmt_ok=0
    break
  fi
done
if [[ $stage1_fmt_ok -eq 1 ]]; then ok; else bad "stage1 source formatting"; fi

# --- Ported CLI behavior cases ----------------------------------------------
cat >"$work/badvar.vc" <<'EOF'
fn main() { print(missing); }
EOF
"$VICE" --json check "$work/badvar.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" && $(wc -l <"$work/err") -eq 1 ]] && grep -q '"code":"E0201"' "$work/err" && grep -q '^{' "$work/err" && grep -q '}$' "$work/err"; then
  ok
else
  bad "--json check single diagnostic contract"
fi

"$VICE" build tests/compiler/cli/dead_roots.vc -o "$work/deadbin" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/deadbin" ]]; then
  nm "$work/deadbin" >"$work/syms" 2>/dev/null
  if grep -q 'vfn_dead' "$work/syms" || grep -q 'vfn_id' "$work/syms"; then
    bad "dead functions emitted by build"
  elif [[ "$("$work/deadbin")" == "1" ]]; then
    ok
  else
    bad "dead_roots binary output"
  fi
else
  bad "build dead_roots exit $rc"
fi

VICE_TEST_VAR=world "$VICE" run tests/compiler/cli/args_env.vc hello >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 5 && ! -s "$work/err" && "$(<"$work/out")" == $'2\nhello\nworld' ]]; then ok; else bad "run args/env/exit contract (rc=$rc out=$(<"$work/out"))"; fi

# --- Manifest-aware commands ------------------------------------------------
rm -rf "$work/proj"
cp -R tests/integration/manifest_project "$work/proj"
(
  cd "$work/proj" || exit 1
  "$VICE" check >"$work/out" 2>"$work/err" && [[ ! -s "$work/out" && ! -s "$work/err" ]] || exit 1
  "$VICE" run >"$work/out" 2>"$work/err" && [[ "$(<"$work/out")" == "42" && ! -s "$work/err" ]] || exit 1
  "$VICE" test >"$work/out" 2>"$work/err" && [[ "$(<"$work/out")" == $'ok test_demo\n1 tests passed' && ! -s "$work/err" ]] || exit 1
  "$VICE" build >"$work/out" 2>"$work/err" || exit 1
  [[ -x ./demo && "$(./demo)" == "42" ]] || exit 1
  "$VICE" fmt --check >"$work/out" 2>"$work/err" || exit 1
)
if [[ $? -eq 0 ]]; then ok; else bad "manifest-aware check/run/test/build/fmt"; fi

# --- Bundled standard libraries / examples / install layout -----------------
libs_fmt_ok=1
for vc in libs/*.vc; do
  if ! "$VICE" fmt --check "$vc" >"$work/out" 2>"$work/err"; then
    libs_fmt_ok=0
    bad "stdlib formatting: $vc"
  fi
done
if [[ $libs_fmt_ok -eq 1 ]]; then ok; fi

VICE_LIBS="$repo_libs" "$VICE" test tests/stdlib/test_suite.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && grep -q "7 tests passed" "$work/out"; then ok; else bad "stdlib test suite (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi

VICE_LIBS="$repo_libs" "$VICE" test tests/stdlib/tui_test.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && grep -q "7 tests passed" "$work/out"; then ok; else bad "tui test suite (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi

VICE_LIBS="$repo_libs" "$VICE" test tests/stdlib/net_test.vc >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && ! -s "$work/err" ]] && grep -q "13 tests passed" "$work/out"; then ok; else bad "net test suite (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi

if python3 tests/integration/tui_pty.py "$VICE" >"$work/out" 2>"$work/err"; then ok; else bad "tui PTY integration (rc=$? out=$(<"$work/out") err=$(<"$work/err"))"; fi

if python3 tests/integration/web_chat.py "$VICE" >"$work/out" 2>"$work/err"; then ok; else bad "web_chat integration (rc=$? out=$(<"$work/out") err=$(<"$work/err"))"; fi

for ex in stdlib_demo collections_demo fs_time_demo modular_demo tui_demo; do
  (
    cd "examples/$ex" || exit 1
    VICE_LIBS="$repo_libs" "$VICE" check >"$work/out" 2>"$work/err" || exit 1
    VICE_LIBS="$repo_libs" "$VICE" run >"$work/$ex.out" 2>"$work/err" || exit 1
    cmp -s "$work/$ex.out" expected.stdout || exit 1
  )
  if [[ $? -eq 0 ]]; then ok; else bad "example project $ex"; fi
done

cat >"$work/readline.vc" <<'EOF'
use io::{print, println, readLine};
fn main() {
    print("p:");
    match (readLine()) {
        Option::Some(s) => { println("got:" + s); }
        Option::None => { println("eof"); }
    }
}
EOF
printf '%s\n' 'from stdin' | VICE_LIBS="$repo_libs" "$VICE" run "$work/readline.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && "$(<"$work/out")" == "p:got:from stdin" && ! -s "$work/err" ]]; then ok; else bad "io print/println/readLine stdin (rc=$rc out=$(<"$work/out") err=$(<"$work/err"))"; fi

cat >"$work/osexit.vc" <<'EOF'
use os::{exit, platform};
fn main() {
    if (platform() == "linux") {
        exit(7);
    }
}
EOF
VICE_LIBS="$repo_libs" "$VICE" run "$work/osexit.vc" >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 7 && ! -s "$work/err" ]]; then ok; else bad "os.exit code (rc=$rc)"; fi

rm -rf "$work/versioned_dep"
mkdir -p "$work/versioned_dep/src"
printf 'name = "dep-demo"\nversion = "0.1.0"\n\n[deps]\nmath = "0.1.0"\n' >"$work/versioned_dep/vice.toml"
cat >"$work/versioned_dep/src/main.vc" <<'EOF'
use math::{sqrt};
fn main() { print(sqrt(9.0)); }
EOF
(
  cd "$work/versioned_dep" || exit 1
  VICE_LIBS="$repo_libs" "$VICE" check >"$work/out" 2>"$work/err" || exit 1
  VICE_LIBS="$repo_libs" "$VICE" run >"$work/vdep.out" 2>"$work/err" || exit 1
  [[ "$(<"$work/vdep.out")" == "3" ]] || exit 1
)
if [[ $? -eq 0 ]]; then ok; else bad "manifest [deps] version syntax"; fi

rm -rf "$work/deps_undeclared"
mkdir -p "$work/deps_undeclared/src"
printf 'name = "dep-undeclared"\nversion = "0.1.0"\n\n[deps]\nmath\n' >"$work/deps_undeclared/vice.toml"
cat >"$work/deps_undeclared/src/main.vc" <<'EOF'
use string::{trim};
fn main() { print(trim(" x ")); }
EOF
(
  cd "$work/deps_undeclared" || exit 1
  VICE_LIBS="$repo_libs" "$VICE" check
) >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -q "\[E0124\]" "$work/err"; then ok; else bad "manifest [deps] undeclared import (rc=$rc err=$(<"$work/err"))"; fi

rm -rf "$work/deps_missing"
mkdir -p "$work/deps_missing/src"
printf 'name = "dep-missing"\nversion = "0.1.0"\n\n[deps]\ndoes_not_exist\n' >"$work/deps_missing/vice.toml"
cat >"$work/deps_missing/src/main.vc" <<'EOF'
fn main() { print(1); }
EOF
(
  cd "$work/deps_missing" || exit 1
  VICE_LIBS="$repo_libs" "$VICE" check
) >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 1 && ! -s "$work/out" ]] && grep -q "\[E0125\]" "$work/err"; then ok; else bad "manifest [deps] missing dependency (rc=$rc err=$(<"$work/err"))"; fi

rm -rf "$work/home"
HOME="$work/home" VICE_BIN="$VICE" bash scripts/install.sh >"$work/out" 2>"$work/err"; rc=$?
if [[ $rc -eq 0 && -x "$work/home/.vice/bin/vice" && $(find "$work/home/.vice/libs" -maxdepth 1 -name '*.vc' | wc -l) -eq 12 ]] && grep -Fq "$work/home/.vice/bin" "$work/home/.bashrc"; then
  (
    cd examples/stdlib_demo || exit 1
    env -u VICE_LIBS HOME="$work/home" "$work/home/.vice/bin/vice" check >"$work/out" 2>"$work/err" || exit 1
    env -u VICE_LIBS HOME="$work/home" "$work/home/.vice/bin/vice" run >"$work/installed.out" 2>"$work/err" || exit 1
    cmp -s "$work/installed.out" expected.stdout || exit 1
  )
  if [[ $? -eq 0 ]]; then ok; else bad "installed ~/.vice layout"; fi
else
  bad "install script (rc=$rc err=$(<"$work/err"))"
fi

echo "conformance: $pass passed, $fail failed"
if [[ $fail -ne 0 ]]; then exit 1; fi
