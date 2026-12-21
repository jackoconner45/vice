#!/usr/bin/env bash
# RC benchmark smoke check (non-gating in v0.3; v0.6 measures against C).
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -n "${VICE:-}" ]]; then
  if [[ ! -x "$VICE" ]]; then
    echo "bench: VICE not executable: $VICE" >&2
    exit 2
  fi
else
  cargo build --release --offline --quiet
  mkdir -p build
  target/release/vice build compiler/src/main.vc -o build/vice
  VICE=build/vice
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
for name in list_sum string_build tree_fold mut_loop; do
  "$VICE" build "bench/$name.vc" -o "$tmp/$name.vice"
  cc -O2 -o "$tmp/$name.c" "bench/c/$name.c"
  "$tmp/$name.vice" > "$tmp/$name.vice.out"
  "$tmp/$name.c" > "$tmp/$name.c.out"
  if diff -u "$tmp/$name.c.out" "$tmp/$name.vice.out" >/dev/null; then
    printf '%-14s ok\n' "$name"
  else
    printf '%-14s FAIL\n' "$name"
    diff -u "$tmp/$name.c.out" "$tmp/$name.vice.out" || true
    fail=1
  fi
done
exit "$fail"
