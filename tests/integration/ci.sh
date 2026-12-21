#!/usr/bin/env bash
# Exercise both CI guards against disposable local repositories.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q -b main origin
cd origin
git config user.name "CI test"
git config user.email test@example.invalid
git config commit.gpgsign false
cp "$root/.gitignore" .
mkdir -p tests/fixtures tests/compiler build
printf '\0fixture' > tests/fixtures/data.bin
echo expected > tests/compiler/example.stdout
git add .
git commit -qm clean
echo local > build/profile
echo local > maintainablity.md
python3 "$root/scripts/check_repo.py"

echo profile > tests/gmon.out
echo cache > build/cache
echo unexpected > report.md
printf '\177ELF\0' > tests/program
git add -f tests/gmon.out build/cache report.md tests/program
git commit -qm artifacts
echo changed >> tests/compiler/example.stdout
echo stray > tests/stray
if python3 "$root/scripts/check_repo.py" 2> "$work/errors"; then exit 1; fi
for path in tests/gmon.out build/cache report.md tests/program tests/compiler/example.stdout tests/stray; do
    grep -Fq "$path" "$work/errors"
done

git fetch -q --no-tags --depth=1 "$root" refs/tags/stage0-freeze:refs/heads/frozen
cd ..
for mode in missing published wrong; do
    case "$mode" in
        published) git -C origin tag stage0-freeze frozen ;;
        wrong) git -C origin tag -f stage0-freeze main ;;
    esac
    git clone -q --no-local --no-tags --depth=1 origin "$mode"
    (
        cd "$mode"
        if [[ $mode == wrong ]]; then
            if bash "$root/scripts/fetch_stage0.sh" 2> "$work/errors"; then exit 1; fi
            grep -q 'unexpected stage0-freeze' "$work/errors"
        else
            bash "$root/scripts/fetch_stage0.sh"
            [[ $(git rev-parse refs/tags/stage0-freeze^{commit}) == "$(git -C "$root" rev-parse refs/tags/stage0-freeze^{commit})" ]]
        fi
    )
done
echo 'CI guards passed'
