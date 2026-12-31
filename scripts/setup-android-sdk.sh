#!/usr/bin/env bash
# Instala el SDK de Android necesario para compilar el APK (cmdline-tools, platform 35, build-tools 35).
# Uso: scripts/setup-android-sdk.sh   (respeta ANDROID_HOME si ya está definido)
set -euo pipefail

SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
CMDLINE_ZIP="https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip"

mkdir -p "$SDK/cmdline-tools"
if [[ ! -x "$SDK/cmdline-tools/latest/bin/sdkmanager" ]]; then
  echo "==> Descargando cmdline-tools de Android"
  TMP_ZIP="$(mktemp /tmp/cmdline-tools.XXXXXX.zip)"
  curl -fsSL -o "$TMP_ZIP" "$CMDLINE_ZIP"
  rm -rf "$SDK/cmdline-tools/cmdline-tools"
  unzip -q -o "$TMP_ZIP" -d "$SDK/cmdline-tools"
  rm -f "$TMP_ZIP"
  rm -rf "$SDK/cmdline-tools/latest"
  mv "$SDK/cmdline-tools/cmdline-tools" "$SDK/cmdline-tools/latest"
fi

SDKMANAGER="$SDK/cmdline-tools/latest/bin/sdkmanager"
echo "==> Aceptando licencias"
yes | "$SDKMANAGER" --sdk_root="$SDK" --licenses >/dev/null 2>&1 || true

echo "==> Instalando platform-tools, platform 35 y build-tools 35.0.0"
"$SDKMANAGER" --sdk_root="$SDK" "platform-tools" "platforms;android-35" "build-tools;35.0.0"

echo "==> SDK listo en $SDK"
echo "    export ANDROID_HOME=\"$SDK\""
