#!/usr/bin/env bash
# Crea el keystore local para firmar el APK release (se guarda en android/keystore/, fuera de git).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
KS_DIR="$ROOT/android/keystore"

if [[ -f "$KS_DIR/keystore.properties" && -f "$KS_DIR/microphone-release.jks" ]]; then
  echo "Ya existe el keystore en $KS_DIR"
  exit 0
fi

mkdir -p "$KS_DIR"
PASS="$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)"

keytool -genkeypair \
  -keystore "$KS_DIR/microphone-release.jks" \
  -alias microphone \
  -keyalg RSA -keysize 2048 -validity 10000 \
  -storepass "$PASS" -keypass "$PASS" \
  -dname "CN=MicroPhone, OU=MicroPhone, O=MicroPhone, C=AR" >/dev/null 2>&1

cat > "$KS_DIR/keystore.properties" <<EOF
storeFile=microphone-release.jks
storePassword=$PASS
keyAlias=microphone
keyPassword=$PASS
EOF

chmod 600 "$KS_DIR/keystore.properties" "$KS_DIR/microphone-release.jks"
echo "Keystore creado en $KS_DIR (no se versiona)"
