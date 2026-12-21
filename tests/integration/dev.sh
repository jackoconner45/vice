#!/usr/bin/env bash
# Keep failure injection and cleanup inside a disposable checkout.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
repo="$tmp/vice demo"
git init -q -b main "$repo"
cp dev "$repo/"
mkdir -p "$repo/tests/integration" "$repo/scripts"
cp scripts/compile_budget.sh "$repo/scripts/"
cd "$repo"

expect_status() {
    local expected=$1 status=0
    shift
    "$@" > "$tmp/log" 2>&1 || status=$?
    if [[ $status != "$expected" ]]; then
        cat "$tmp/log" >&2
        echo "expected $expected, got $status from $*" >&2
        exit 1
    fi
}

echo 'exit 37' > tests/integration/ci.sh
expect_status 37 ./dev test workflow
grep -Fq 'tests/integration/ci.sh' "$tmp/log"
expect_status 2 ./dev test unknown
expect_status 2 ./dev clean unexpected

# Simulate a stage1 that fails on the first timed check.
cat > stage0 <<'FAKE'
#!/bin/sh
if [ "$1" = build ]; then cp "$0" "$4"; exit 0; fi
exit 43
FAKE
chmod +x stage0
expect_status 43 env STAGE0="$PWD/stage0" bash scripts/compile_budget.sh --check
grep -Fq 'check compiler/src/main.vc' "$tmp/log"

mkdir -p build/{profiles,experiments} bench/bin
touch build/vice build/profiles/gmon.out build/experiments/main.vc bench/bin/list_sum.vice
./dev clean
[[ ! -e build/vice && ! -e bench/bin/list_sum.vice ]]
[[ -f build/profiles/gmon.out && -f build/experiments/main.vc ]]
mv build ../other
touch ../other/vice
ln -s ../other build
./dev clean
[[ -f ../other/vice ]]
echo 'dev command tests passed'
