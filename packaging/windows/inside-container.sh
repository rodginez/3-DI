#!/usr/bin/env bash
# Executado dentro do contêiner (ver build.sh).
set -euo pipefail
VERSION="$1"
TARGET=x86_64-pc-windows-gnu
DIST=/src/dist

cargo build --release --locked --target "$TARGET"
BIN="$CARGO_TARGET_DIR/$TARGET/release/prompt3d.exe"

echo "== DLLs importadas pelo executável"
x86_64-w64-mingw32-objdump -p "$BIN" | grep "DLL Name" | sort -u

mkdir -p "$DIST"
echo "== instalador"
makensis -V2 -DVERSION="$VERSION" -DBIN="$BIN" -DSRCDIR=/src -DOUTDIR="$DIST" /src/packaging/windows/installer.nsi

echo "== versão portátil (zip)"
STAGE=$(mktemp -d)/prompt3d-$VERSION-windows-x64
mkdir -p "$STAGE/exemplos"
cp "$BIN" "$STAGE/"
cp /src/examples/*.json "$STAGE/exemplos/"
cp /src/packaging/windows/LEIA-ME.txt "$STAGE/"
(cd "$(dirname "$STAGE")" && rm -f "$DIST/prompt3d-$VERSION-windows-x64.zip" && zip -qr "$DIST/prompt3d-$VERSION-windows-x64.zip" "$(basename "$STAGE")")

ls -la "$DIST"
