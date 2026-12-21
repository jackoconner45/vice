#!/usr/bin/env bash
# Exercise the workflow in a disposable repository, including paths with spaces.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
repo="$tmp/vice demo"
unset VICE_TASK_ACTIVE
git init -q -b main "$repo"
mkdir "$repo/scripts"
cp "$(dirname "$0")/../../scripts/task" "$repo/scripts/"
cd "$repo"
git config user.name 'Workflow test'
git config user.email 'test@example.invalid'
git config commit.gpgsign false
printf '/build/\n/.pi/\n' > .gitignore
git add scripts/task .gitignore
git commit -qm base

reject() {
    if "$@" >/dev/null 2>&1; then
        echo "unexpected success: $*" >&2
        exit 1
    fi
}

reject scripts/task start ../bad
reject scripts/task run true
a=$(scripts/task start alpha)
b=$(scripts/task start beta)
reject scripts/task start alpha
for tree in "$a" "$b"; do
    (cd "$tree"
     scripts/task run bash -c 'test "$CARGO_TARGET_DIR" = "$PWD/target" && test "$VICE_LIBS" = "$PWD/libs"'
     reject scripts/task run false
     reject scripts/task run scripts/task run true
     echo data > "$(basename "$tree").txt"
     git add -- *.txt
     git commit -qm change)
done
reject scripts/task remove alpha
touch "$a/untracked"
reject scripts/task merge alpha
rm "$a/untracked"
echo dirty >> scripts/task
reject scripts/task merge alpha
git restore scripts/task
scripts/task merge alpha
merge=$(git rev-parse HEAD)
reject scripts/task merge beta
git -C "$b" merge --no-edit main
scripts/task merge beta
touch "$a/untracked"
reject scripts/task remove alpha
rm "$a/untracked"
mkdir "$a/.pi" "$a/build"
touch "$a/.pi/settings" "$a/build/ignored"
reject scripts/task remove alpha
rm "$a/.pi/settings"
scripts/task remove alpha
scripts/task remove beta
git revert --no-edit -m 1 "$merge"
[[ -f beta.txt && ! -e alpha.txt && ! -d "$a" && ! -d "$b" ]]
echo 'worktree workflow passed'
