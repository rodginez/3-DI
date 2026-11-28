#!/usr/bin/env bash
# Gera o instalador do Windows (dist/prompt3d-<versão>-setup.exe) e a versão portátil (.zip).
# Requer apenas Docker; funciona em macOS, Linux e Windows (WSL).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | cut -d'"' -f2)"
IMAGE=prompt3d-windows-build

docker build -t "$IMAGE" "$ROOT/packaging/windows"
docker run --rm \
  -v "$ROOT":/src \
  -v prompt3d-cargo-registry:/usr/local/cargo/registry \
  -v prompt3d-windows-target:/target \
  -e CARGO_TARGET_DIR=/target \
  "$IMAGE" bash /src/packaging/windows/inside-container.sh "$VERSION"

echo
echo "Pronto: $ROOT/dist/prompt3d-$VERSION-setup.exe"
