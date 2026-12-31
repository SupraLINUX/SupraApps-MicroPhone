#!/usr/bin/env bash
# Compila ambos artefactos: AppImage de Linux y APK release de Android -> dist/
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

"$ROOT/scripts/build-appimage.sh"
"$ROOT/scripts/build-android.sh" release

echo "==> Artefactos listos:"
ls -lh "$ROOT/dist"/MicroPhone-x86_64.AppImage "$ROOT/dist"/MicroPhone.apk
