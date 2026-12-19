#!/usr/bin/env bash
# Build a full-source archive from a committed tree, including the pinned
# contents of every Git submodule. GitHub's auto-generated "Source code"
# archives omit submodules, so release assets ship this archive instead.
set -euo pipefail

output="${1:?usage: scripts/make-source-archive.sh <output.tar.gz> [git-ref]}"
ref="${2:-HEAD}"
root="$(git rev-parse --show-toplevel)"
output="$(cd "$(dirname "$output")" 2>/dev/null && pwd || (mkdir -p "$(dirname "$output")" && cd "$(dirname "$output")" && pwd))/$(basename "$output")"

version="$(git -C "$root" show "$ref:src-tauri/Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p' | head -n1)"
[ -n "$version" ] || { echo "error: could not read version from $ref:src-tauri/Cargo.toml" >&2; exit 1; }
prefix="${WHATRUST_SOURCE_PREFIX:-whatRust-$version}"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/$prefix"

git -C "$root" archive --format=tar "$ref" | tar -xf - -C "$tmp/$prefix"

while IFS=' ' read -r _ submodule; do
  [ -n "$submodule" ] || continue
  pinned="$(git -C "$root" ls-tree "$ref" -- "$submodule" | awk 'NR == 1 { print $3 }')"
  [ -n "$pinned" ] || {
    echo "error: could not read the pinned commit for submodule '$submodule' in $ref" >&2
    exit 1
  }
  if ! git -C "$root/$submodule" cat-file -e "${pinned}^{commit}" 2>/dev/null; then
    echo "error: Git submodule '$submodule' is uninitialized or missing pinned commit $pinned." >&2
    echo "Run: git submodule update --init --recursive" >&2
    exit 1
  fi
  mkdir -p "$tmp/$prefix/$submodule"
  git -C "$root/$submodule" archive --format=tar "$pinned" | tar -xf - -C "$tmp/$prefix/$submodule"
done < <(git -C "$root" config -f "$root/.gitmodules" --get-regexp '^submodule\..*\.path$' 2>/dev/null || true)

mkdir -p "$(dirname "$output")"
tar --sort=name --mtime='UTC 2020-01-01' --owner=0 --group=0 --numeric-owner \
  -czf "$output" -C "$tmp" "$prefix"
echo "$output"
