#!/usr/bin/env bash
# Install Vice (self-hosted compiler + bundled standard libraries).
# Works from a repo checkout (`bash scripts/install.sh`) or piped from GitHub:
#   curl -fsSL https://github.com/jackoconner45/vice/raw/main/scripts/install.sh | bash
# Libraries go to ~/.vice/libs/; the binary goes to ~/.vice/bin/vice
# (overridable with PREFIX). The install directory is added to your shell PATH.
set -euo pipefail

prefix="${PREFIX:-$HOME/.vice}"
bin_dir="$prefix/bin"
install_bin="$bin_dir/vice"
libs_dir="$HOME/.vice/libs"
tmp=""
cleanup() {
  if [[ -n "$tmp" && -d "$tmp" ]]; then rm -rf "$tmp"; fi
}
trap cleanup EXIT

build_from_source() {
  local root=$1
  if ! command -v cargo >/dev/null 2>&1; then
    echo "install: cargo is required to build Vice from source" >&2
    exit 2
  fi
  if ! command -v as >/dev/null 2>&1 || ! command -v cc >/dev/null 2>&1; then
    echo "install: GNU as and a cc linker driver are required to build Vice" >&2
    exit 2
  fi
  echo "install: building Vice from source..." >&2
  (
    cd "$root"
    cargo build --release --offline --quiet
    mkdir -p build
    target/release/vice build compiler/src/main.vc -o build/vice
  )
}

bin_src="${VICE_BIN:-}"
libs_src=""

# Local checkout mode: script lives next to ../libs and ../compiler.
script_path="${BASH_SOURCE[0]:-}"
if [[ -n "$script_path" && -f "$script_path" ]]; then
  local_root="$(cd "$(dirname "$script_path")/.." && pwd)"
  if [[ -f "$local_root/libs/math.vc" && -f "$local_root/compiler/src/main.vc" ]]; then
    libs_src="$local_root/libs"
    if [[ -z "$bin_src" ]]; then
      if [[ -x "$local_root/build/vice" ]]; then
        bin_src="$local_root/build/vice"
      else
        build_from_source "$local_root"
        bin_src="$local_root/build/vice"
      fi
    fi
  fi
fi

# Remote mode (e.g. curl ... | bash): use a release tarball if available,
# otherwise download the source tarball and build it with the local toolchain.
if [[ -z "$bin_src" || -z "$libs_src" ]]; then
  tmp="$(mktemp -d)"
  release_url="${VICE_RELEASE_URL:-https://github.com/jackoconner45/vice/releases/latest/download/vice-linux-x86_64.tar.gz}"
  if [[ -z "$bin_src" ]] && curl -fsSL "$release_url" -o "$tmp/release.tar.gz" 2>/dev/null; then
    mkdir -p "$tmp/release"
    if tar -xzf "$tmp/release.tar.gz" -C "$tmp/release" 2>/dev/null; then
      if [[ -z "$bin_src" && -x "$tmp/release/vice" ]]; then
        bin_src="$tmp/release/vice"
      elif [[ -z "$bin_src" && -x "$tmp/release/bin/vice" ]]; then
        bin_src="$tmp/release/bin/vice"
      fi
      if [[ -z "$libs_src" && -d "$tmp/release/libs" ]]; then
        libs_src="$tmp/release/libs"
      fi
    fi
  fi
  if [[ -z "$bin_src" || -z "$libs_src" ]]; then
    if [[ -z "$bin_src" || -z "$libs_src" ]]; then
      src_url="${VICE_SOURCE_URL:-https://github.com/jackoconner45/vice/archive/refs/heads/main.tar.gz}"
      curl -fsSL "$src_url" -o "$tmp/source.tar.gz"
      mkdir -p "$tmp/source"
      tar -xzf "$tmp/source.tar.gz" -C "$tmp/source"
      src_root="$(find "$tmp/source" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
      if [[ -z "$src_root" || ! -f "$src_root/compiler/src/main.vc" ]]; then
        echo "install: downloaded archive did not contain a Vice source tree" >&2
        exit 2
      fi
      if [[ -z "$bin_src" ]]; then
        build_from_source "$src_root"
        bin_src="$src_root/build/vice"
      fi
      if [[ -z "$libs_src" ]]; then
        libs_src="$src_root/libs"
      fi
    fi
  fi
fi

if [[ ! -x "$bin_src" ]]; then
  echo "install: compiler binary not found or not executable: $bin_src" >&2
  exit 2
fi
if [[ ! -d "$libs_src" ]]; then
  echo "install: bundled libs directory not found: $libs_src" >&2
  exit 2
fi

mkdir -p "$bin_dir" "$libs_dir"
cp "$bin_src" "$install_bin"
chmod +x "$install_bin"
cp "$libs_src"/*.vc "$libs_dir/"

# Add the install directory to the PATH in the user's shell startup files.
rc_files=()
for name in .bashrc .bash_profile .zshrc .profile; do
  if [[ -f "$HOME/$name" ]]; then
    rc_files+=("$HOME/$name")
  fi
done
if [[ ! -f "$HOME/.bashrc" ]]; then
  rc_files+=("$HOME/.bashrc")
fi
if [[ ! -f "$HOME/.profile" ]]; then
  rc_files+=("$HOME/.profile")
fi
if { command -v zsh >/dev/null 2>&1 || [[ -n "${ZSH_VERSION:-}" ]]; } && [[ ! -f "$HOME/.zshrc" ]]; then
  rc_files+=("$HOME/.zshrc")
fi
for rc in "${rc_files[@]}"; do
  if ! grep -Fq "# >>> vice >>>" "$rc" 2>/dev/null; then
    printf '\n# >>> vice >>>\nexport PATH="%s:$PATH"\n# <<< vice <<<\n' "$bin_dir" >>"$rc"
  fi
done

echo "installed vice -> $install_bin"
echo "installed libs -> $libs_dir"
echo "added $bin_dir to PATH in shell startup files; open a new shell or source your shell rc file"
