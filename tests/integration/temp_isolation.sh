#!/usr/bin/env bash
# Exercise direct invocations with the same relative paths and a shared TMPDIR.
set -euo pipefail
vice=$(realpath "${1:-build/vice}")
work=$(mktemp -d)
work=$(realpath "$work")
trap 'rm -rf "$work"' EXIT
REAL_AS=$(command -v as)
export TMPDIR="$work/shared temp" REAL_AS
mkdir "$TMPDIR" "$work/bin" "$work/left" "$work/right"
export PATH="$work/bin:$PATH"

# Hold both assemblers until their input files coexist.
cat > "$work/bin/as" <<'SH'
#!/usr/bin/env bash
set -eu
if [[ -n ${PEER:-} ]]; then
    [[ "$4" == "$TMPDIR"/*/* && "${3%/*}" == "${4%/*}" ]]
    [[ $(stat -c %a "${4%/*}") == 700 ]]
    echo "$4" > "ready-$phase"
    for i in {1..500}; do
        [[ -s "../$PEER/ready-$phase" ]] && break
        sleep 0.01
    done
    [[ -s "../$PEER/ready-$phase" && "$4" != "$(cat "../$PEER/ready-$phase")" ]]
fi
exec "$REAL_AS" "$@"
SH
chmod +x "$work/bin/as"

probe() (
    cd "$work/$1"
    cat > main.vc <<VC
fn main() { print("$1"); }
fn test_$1() { print("$1"); }
VC
    export PEER="$2" phase=build
    "$vice" build main.vc -o program
    [[ $(./program) == "$1" ]]
    phase=run
    [[ $("$vice" run main.vc) == "$1" ]]
    phase=test
    "$vice" test main.vc > result
    grep -qx "ok test_$1" result
)
probe left right & left=$!
probe right left & right=$!
failed=0
wait "$left" || failed=1
wait "$right" || failed=1
[[ $failed == 0 ]]

cd "$work/left"
printf 'fn main() { exit(7); }\n' > fail.vc
status=0
"$vice" run fail.vc || status=$?
[[ $status == 7 ]]
for tool in cc as; do
    cat > "$work/bin/$tool" <<'SH'
#!/bin/sh
while [ "$#" -gt 1 ]; do
    if [ "$1" = -o ]; then
        : > "$2"
        exit 1
    fi
    shift
done
exit 1
SH
    chmod +x "$work/bin/$tool"
    status=0
    "$vice" run main.vc 2> error || status=$?
    [[ $status == 2 ]]
    if [[ $tool == cc ]]; then
        grep -q 'linker failed' error
    else
        grep -q 'assembler failed' error
    fi
done
status=0
TMPDIR="$work/missing" "$vice" run main.vc 2> error || status=$?
[[ $status == 2 ]]
grep -q 'cannot create temporary build directory' error
[[ -z $(ls -A "$TMPDIR") ]]
echo 'temporary file isolation passed'
