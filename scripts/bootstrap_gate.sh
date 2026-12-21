#!/usr/bin/env bash
# Self-hosting bootstrap gate: freeze check -> stage0 builds stage1 -> stage1
# builds stage2 -> stage2 builds stage3 -> byte-identical fixpoint -> stage1
# conformance and stage0/stage1 differential parity.
# usage: scripts/bootstrap_gate.sh [--skip-conformance]
set -euo pipefail
cd "$(dirname "$0")/.."

skip_conformance=0
case "${1:-}" in
  "") ;;
  --skip-conformance) skip_conformance=1 ;;
  *) echo "usage: $0 [--skip-conformance]" >&2; exit 2 ;;
esac

# --- Stage0 freeze check ----------------------------------------------------
if ! git rev-parse --verify --quiet refs/tags/stage0-freeze >/dev/null; then
  echo "bootstrap: missing stage0-freeze tag; see docs/development/self-hosting.md" >&2
  exit 1
fi
if ! git diff --quiet refs/tags/stage0-freeze -- src Cargo.toml Cargo.lock; then
  echo "bootstrap: frozen stage0 (src/, Cargo.toml, Cargo.lock) changed since stage0-freeze:" >&2
  git diff --stat refs/tags/stage0-freeze -- src Cargo.toml Cargo.lock >&2
  exit 1
fi
if [[ -n "$(git status --porcelain -- src Cargo.toml Cargo.lock)" ]]; then
  echo "bootstrap: frozen stage0 has uncommitted changes" >&2
  git status --short -- src Cargo.toml Cargo.lock >&2
  exit 1
fi

# --- Stage1 source sanity ----------------------------------------------------
if [[ ! -f compiler/src/main.vc ]]; then
  echo "bootstrap: compiler/src/main.vc not found" >&2
  exit 1
fi
python3 scripts/check_asm.py
python3 tools/compiler_deps.py
if find compiler -name '*.rs' -print -quit | grep -q .; then
  echo "bootstrap: compiler/ must not contain Rust sources" >&2
  exit 1
fi
if find compiler/src -type f ! -name '*.vc' -print -quit | grep -q .; then
  echo "bootstrap: compiler/src/ must contain only .vc sources" >&2
  find compiler/src -type f ! -name '*.vc' >&2
  exit 1
fi

if [[ -n "${STAGE0:-}" ]]; then
  stage0=$STAGE0
else
  cargo build --release --offline --quiet
  stage0="$PWD/target/release/vice"
fi
if [[ ! -x "$stage0" ]]; then echo "bootstrap: stage0 binary not executable: $stage0" >&2; exit 1; fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# --- Bootstrap chain ---------------------------------------------------------
"$stage0" build compiler/src/main.vc -o "$work/stage1"
VICE_VERIFY_IR=1 "$work/stage1" build compiler/src/main.vc -o "$work/stage2"
"$work/stage2" build compiler/src/main.vc -o "$work/stage3"

# Fixpoint: stage1 and stage2 produce identical output for the compiler source.
if ! cmp -s "$work/stage2" "$work/stage3"; then
  echo "bootstrap: fixpoint failed (stage2 != stage3)" >&2
  sha256sum "$work/stage2" "$work/stage3" >&2
  exit 1
fi
# Full parity: stage1 built by stage0 matches stage2 built by stage1.
if ! cmp -s "$work/stage1" "$work/stage2"; then
  echo "bootstrap: stage1 built by stage0 differs from stage2 built by stage1" >&2
  sha256sum "$work/stage1" "$work/stage2" >&2
  exit 1
fi
echo "bootstrap: fixpoint ok (stage1 == stage2 == stage3)"
python3 scripts/reproducibility.py "$stage0"

# --- Stage1 source formatting ------------------------------------------------
fmt_fail=0
for vc in compiler/src/*.vc; do
  if ! "$work/stage1" fmt --check "$vc" >/dev/null 2>&1; then
    echo "bootstrap: stage1 source formatting differs: $vc" >&2
    fmt_fail=1
  fi
done
if [[ "$fmt_fail" -ne 0 ]]; then exit 1; fi

if [[ "$skip_conformance" -eq 0 ]]; then
  bash tests/integration/temp_isolation.sh "$work/stage1"
  VICE_VERIFY_IR=1 scripts/conformance.sh "$work/stage1"
  VICE_VERIFY_IR=1 scripts/differential_test.sh "$stage0" "$work/stage1"
fi
echo "bootstrap: gate passed"
