#!/usr/bin/env bash
# Build mediaremote-adapter (https://github.com/ungive/mediaremote-adapter, BSD-3-Clause)
# dan salin hasilnya ke src-tauri/resources/macos/ agar ikut di-bundle ke .app.
# Hanya untuk macOS. Butuh: git, cmake, Xcode Command Line Tools.
set -euo pipefail

REF="${MEDIAREMOTE_REF:-master}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/src-tauri/resources/macos"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

git clone --depth 1 --branch "$REF" https://github.com/ungive/mediaremote-adapter.git "$WORK/src"
echo "mediaremote-adapter commit: $(git -C "$WORK/src" rev-parse HEAD)"

cmake -S "$WORK/src" -B "$WORK/build" -DCMAKE_BUILD_TYPE=Release
cmake --build "$WORK/build" --config Release

mkdir -p "$OUT"
rm -rf "$OUT/MediaRemoteAdapter.framework"
# -R + -P menjaga symlink di dalam .framework
cp -RP "$WORK/build/MediaRemoteAdapter.framework" "$OUT/"
cp "$WORK/src/bin/mediaremote-adapter.pl" "$OUT/"
cp "$WORK/src/LICENSE" "$OUT/LICENSE-mediaremote-adapter" 2>/dev/null || true
echo "Selesai: $OUT"
ls -la "$OUT"
