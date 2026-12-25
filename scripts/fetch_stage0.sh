#!/usr/bin/env bash
# Populate a fresh checkout without moving an existing freeze tag.
set -euo pipefail

ref=refs/tags/stage0-freeze
frozen=269d0caa5c3d95524feee286a3b881d2452ccfcc
if git ls-remote --exit-code origin "$ref" >/dev/null; then
    git fetch --no-tags --depth=1 origin "$ref:$ref"
else
    status=$?
    [[ $status == 2 ]] || exit "$status"
    echo "origin lacks $ref; using pinned stage0 commit $frozen" >&2
    if ! git cat-file -e "$frozen^{commit}" 2>/dev/null; then
        git fetch --no-tags --depth=1 origin "$frozen"
    fi
    if ! git show-ref --verify --quiet "$ref"; then
        git tag stage0-freeze "$frozen"
    fi
fi
if [[ $(git rev-parse "$ref^{commit}") != "$frozen" ]]; then
    echo "unexpected stage0-freeze commit, expected $frozen" >&2
    exit 1
fi
