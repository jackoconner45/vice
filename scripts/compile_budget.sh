#!/usr/bin/env bash
# Compile-time budget gate for the bootstrapped self-hosted stage1 compiler.
# Frozen stage0 is built only as the offline bootstrap prerequisite, never gated.
set -euo pipefail
cd "$(dirname "$0")/.."

check=0
case "${1:-}" in
  --check) check=1 ;;
  "") ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

now_ms() { echo $(( $(date +%s%N) / 1000000 )); }

time_ms() {
  local start end
  start=$(now_ms)
  "$@" >/dev/null || {
    local status=$?
    printf 'compile budget: command failed (%d):' "$status" >&2
    printf ' %q' "$@" >&2
    printf '\n' >&2
    return "$status"
  }
  end=$(now_ms)
  echo $(( end - start ))
}

median() {
  printf '%s\n' "$@" | sort -n | awk '{a[NR]=$1} END {
    if (NR % 2) print a[(NR+1)/2];
    else printf "%d\n", int((a[NR/2] + a[NR/2+1]) / 2);
  }'
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# --- Bootstrap stage1 using the frozen stage0 prerequisite -------------------
if [[ -n "${STAGE0:-}" ]]; then
  stage0=$STAGE0
else
  cargo build --release --offline --quiet
  stage0="$PWD/target/release/vice"
fi
if [[ ! -x "$stage0" ]]; then
  echo "compile budget: stage0 binary not executable: $stage0" >&2
  exit 2
fi
"$stage0" build compiler/src/main.vc -o "$tmp/vice"
bin="$tmp/vice"
if [[ ! -x "$bin" ]]; then
  echo "compile budget: stage1 bootstrap failed" >&2
  exit 2
fi

fail=0
report() { # name value ceiling (empty ceiling = info)
  local name=$1 value=$2 ceiling=$3
  printf '%-34s %5d ms' "$name" "$value"
  if [[ -n "$ceiling" ]]; then
    if (( value > ceiling )); then
      printf '  ceiling %d ms  FAIL\n' "$ceiling"
      fail=1
    else
      printf '  ceiling %d ms  ok\n' "$ceiling"
    fi
  else
    printf '  info\n'
  fi
}

echo "compile budget (stage1, $(uname -sr), $(nproc) cores, $(rustc --version | cut -d' ' -f2), $(cc --version 2>/dev/null | head -1))"

self_check_runs=()
for _ in 1 2 3 4 5; do
  self_check_runs+=("$(time_ms "$bin" check compiler/src/main.vc)")
done
report "stage1 self check (median 5)" "$(median "${self_check_runs[@]}")" 500

self_build_runs=()
for _ in 1 2 3 4 5; do
  self_build_runs+=("$(time_ms "$bin" build compiler/src/main.vc -o "$tmp/self-bin")")
done
report "stage1 self build (median 5)" "$(median "${self_build_runs[@]}")" 5000

run_runs=()
for _ in 1 2 3 4 5; do
  run_runs+=("$(time_ms "$bin" run hello.vc)")
done
report "vice run hello.vc (median 5)" "$(median "${run_runs[@]}")" ""

check_runs=()
for _ in 1 2 3 4 5; do
  check_runs+=("$(time_ms "$bin" check hello.vc)")
done
report "vice check hello.vc (median 5)" "$(median "${check_runs[@]}")" 25

build_runs=()
for _ in 1 2 3 4 5; do
  build_runs+=("$(time_ms "$bin" build hello.vc -o "$tmp/hello-bin")")
done
report "vice build hello.vc (median 5)" "$(median "${build_runs[@]}")" 150

if [[ -f bench/corpus/main.vc ]]; then
  ccheck_runs=()
  for _ in 1 2 3 4 5; do
    ccheck_runs+=("$(time_ms "$bin" check bench/corpus/main.vc)")
  done
  report "vice check corpus (median 5)" "$(median "${ccheck_runs[@]}")" 250
  cbuild_runs=()
  for _ in 1 2 3 4 5; do
    cbuild_runs+=("$(time_ms "$bin" build bench/corpus/main.vc -o "$tmp/corpus-bin")")
  done
  report "vice build corpus (median 5)" "$(median "${cbuild_runs[@]}")" 1000
fi

t_runs=()
for _ in 1 2 3 4 5; do
  t_runs+=("$(time_ms "$bin" test tests/compiler/test_suite.vc)")
done
report "vice test golden suite (median 5)" "$(median "${t_runs[@]}")" 2000

if [[ "$check" -eq 1 && "$fail" -eq 1 ]]; then
  echo "compile budget: FAIL"
  exit 1
fi
echo "compile budget: ok"
