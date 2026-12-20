#!/usr/bin/env bash
# Compile-time budget gate (docs/decisions.md §5). Medians only; no flaky single runs.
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
  "$@" >/dev/null 2>&1
  end=$(now_ms)
  echo $(( end - start ))
}

median() {
  printf '%s\n' "$@" | sort -n | awk '{a[NR]=$1} END {
    if (NR % 2) print a[(NR+1)/2];
    else printf "%d\n", int((a[NR/2] + a[NR/2+1]) / 2);
  }'
}

probe_rc() {
  set +e
  "$@" >/dev/null 2>&1
  local rc=$?
  set -e
  echo "$rc"
}

tmp_release=$(mktemp -d)
tmp_debug=$(mktemp -d)
trap 'rm -rf "$tmp_release" "$tmp_debug"' EXIT

clean_release=$(CARGO_TARGET_DIR="$tmp_release" time_ms cargo build --release --offline --quiet)
clean_debug=$(CARGO_TARGET_DIR="$tmp_debug" time_ms cargo build --offline --quiet)

inc_runs=()
for _ in 1 2 3 4 5; do
  touch src/main.rs
  inc_runs+=("$(CARGO_TARGET_DIR="$tmp_debug" time_ms cargo build --offline --quiet)")
done
incremental=$(median "${inc_runs[@]}")

test_ms=$(time_ms cargo test --offline --quiet)

bin="$tmp_release/release/vice"
run_runs=()
for _ in 1 2 3 4 5; do
  run_runs+=("$(time_ms "$bin" run hello.vc)")
done
run_median=$(median "${run_runs[@]}")

check_median=""
if [[ "$(probe_rc "$bin" check hello.vc)" != "2" ]]; then
  check_runs=()
  for _ in 1 2 3 4 5; do
    check_runs+=("$(time_ms "$bin" check hello.vc)")
  done
  check_median=$(median "${check_runs[@]}")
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

echo "compile budget ($(uname -sr), $(nproc) cores, $(rustc --version | cut -d' ' -f2), $(cc --version 2>/dev/null | head -1))"
report "clean release build" "$clean_release" 10000
report "clean debug build" "$clean_debug" 5000
report "incremental build (median 5)" "$incremental" 500
report "cargo test" "$test_ms" 3000
report "vice run hello.vc (median 5)" "$run_median" ""
if [[ -n "$check_median" ]]; then
  report "vice check hello.vc (median 5)" "$check_median" 25
else
  echo "vice check hello.vc               skipped (subcommand not implemented yet)"
fi

build_runs=()
for _ in 1 2 3 4 5; do
  build_runs+=("$(time_ms "$bin" build hello.vc -o "$tmp_release/hello-bin")")
done
build_median=$(median "${build_runs[@]}")
report "vice build hello.vc (median 5)" "$build_median" 150

if [[ -f corpus/main.vc ]]; then
  ccheck_runs=()
  for _ in 1 2 3 4 5; do
    ccheck_runs+=("$(time_ms "$bin" check corpus/main.vc)")
  done
  ccheck_median=$(median "${ccheck_runs[@]}")
  report "vice check corpus (median 5)" "$ccheck_median" 250
  cbuild_runs=()
  for _ in 1 2 3 4 5; do
    cbuild_runs+=("$(time_ms "$bin" build corpus/main.vc -o "$tmp_release/corpus-bin")")
  done
  cbuild_median=$(median "${cbuild_runs[@]}")
  report "vice build corpus (median 5)" "$cbuild_median" 1000
fi

t_runs=()
for _ in 1 2 3 4 5; do
  t_runs+=("$(time_ms "$bin" test tests/golden/test_suite.vc)")
done
t_median=$(median "${t_runs[@]}")
report "vice test golden suite (median 5)" "$t_median" 2000

if [[ "$check" -eq 1 && "$fail" -eq 1 ]]; then
  echo "compile budget: FAIL"
  exit 1
fi
echo "compile budget: ok"
