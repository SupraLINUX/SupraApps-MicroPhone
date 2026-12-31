#!/usr/bin/env bash
# Compila la app Android: por defecto el APK release firmado -> dist/MicroPhone.apk
# Uso: scripts/build-android.sh [release|debug]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID_DIR="$ROOT/android"
DIST="$ROOT/dist"
VARIANT="${1:-release}"

# SDK de Android
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
if [[ ! -d "$SDK/platforms" ]]; then
  echo "No se encontró el SDK de Android en $SDK (definí ANDROID_HOME)." >&2
  exit 1
fi
export ANDROID_HOME="$SDK"
export ANDROID_SDK_ROOT="$SDK"

# Gradle 8.11 + AGP 8.7 funcionan con JDK 17–21; si el JDK activo no es 21 buscamos uno.
if [[ -z "${JAVA_HOME:-}" ]] || ! "${JAVA_HOME}/bin/java" -version 2>&1 | grep -qE '"(17|21)\.'; then
  for candidate in \
    /usr/lib/jvm/java-21-openjdk-amd64 \
    /usr/lib/jvm/java-21-openjdk \
    /usr/lib/jvm/java-17-openjdk-amd64 \
    /usr/lib/jvm/temurin-21-jdk-amd64 \
    /usr/lib/jvm/temurin-17-jdk-amd64; do
    if [[ -x "$candidate/bin/java" ]]; then
      export JAVA_HOME="$candidate"
      break
    fi
  done
fi
echo "==> JAVA_HOME=${JAVA_HOME:-<el del sistema>}"
echo "==> ANDROID_HOME=$ANDROID_HOME"

mkdir -p "$DIST"

if [[ "$VARIANT" == "debug" ]]; then
  (cd "$ANDROID_DIR" && ./gradlew assembleDebug)
  cp "$ANDROID_DIR/app/build/outputs/apk/debug/app-debug.apk" "$DIST/MicroPhone-debug.apk"
  echo "==> Listo: $DIST/MicroPhone-debug.apk"
else
  if [[ ! -f "$ANDROID_DIR/keystore/keystore.properties" ]]; then
    "$ROOT/scripts/create-keystore.sh"
  fi
  (cd "$ANDROID_DIR" && ./gradlew assembleRelease)
  cp "$ANDROID_DIR/app/build/outputs/apk/release/app-release.apk" "$DIST/MicroPhone.apk"
  echo "==> Listo: $DIST/MicroPhone.apk"
fi
ls -lh "$DIST"/MicroPhone*.apk
