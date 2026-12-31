#!/usr/bin/env bash
# Compila la app de Linux y genera dist/MicroPhone-x86_64.AppImage
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TOOLS="$ROOT/.tools"
DIST="$ROOT/dist"
APP="$ROOT/linux"
APPDIR="$APP/target/appimage/MicroPhone.AppDir"
APP_ID="com.microphone.app"

mkdir -p "$TOOLS" "$DIST"

fetch() {
  local url="$1" dest="$2"
  if [[ ! -x "$dest" ]]; then
    echo "==> Descargando $(basename "$dest")"
    curl -fSL -o "$dest" "$url"
    chmod +x "$dest"
  fi
}

fetch "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage" \
      "$TOOLS/linuxdeploy-x86_64.AppImage"
fetch "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage" \
      "$TOOLS/appimagetool-x86_64.AppImage"

export APPIMAGE_EXTRACT_AND_RUN=1
export ARCH=x86_64

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  echo "==> Compilando binario release"
  (cd "$APP" && cargo build --release)
fi

rm -rf "$APPDIR"
mkdir -p "$APPDIR" "$APP/target/appimage"
# linuxdeploy usa el nombre del archivo de icono como nombre del icono: debe coincidir con Icon=com.microphone.app
ICON_STAGE="$APP/target/appimage/$APP_ID.png"
cp "$APP/assets/icon-512.png" "$ICON_STAGE"

echo "==> Armando AppDir con linuxdeploy"
"$TOOLS/linuxdeploy-x86_64.AppImage" \
  --appdir "$APPDIR" \
  --executable "$APP/target/release/microphone" \
  --desktop-file "$APP/packaging/$APP_ID.desktop" \
  --icon-file "$ICON_STAGE" \
  --exclude-library "libEGL.so*" \
  --exclude-library "libGL.so*" \
  --exclude-library "libGLX.so*" \
  --exclude-library "libGLdispatch.so*" \
  --exclude-library "libOpenGL.so*" \
  --exclude-library "libdrm.so*" \
  --exclude-library "libgbm.so*" \
  --exclude-library "libvulkan.so*" \
  --exclude-library "libcuda.so*"

# Nombres canónicos dentro del AppDir (archivos regulares, no symlinks, para que
# las herramientas de integración como Gearlever/AppImageLauncher los encuentren).
rm -f "$APPDIR/$APP_ID.desktop" "$APPDIR/$APP_ID.png" "$APPDIR/.DirIcon"
cp "$APP/packaging/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
cp "$APP/packaging/$APP_ID.desktop" "$APPDIR/usr/share/applications/$APP_ID.desktop"
cp "$APP/assets/icon-512.png" "$APPDIR/$APP_ID.png"
cp "$APP/assets/icon-512.png" "$APPDIR/.DirIcon"
install -Dm644 "$APP/assets/icon-128.png" "$APPDIR/usr/share/icons/hicolor/128x128/apps/$APP_ID.png"
install -Dm644 "$APP/assets/icon-256.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/$APP_ID.png"
install -Dm644 "$APP/assets/icon-512.png" "$APPDIR/usr/share/icons/hicolor/512x512/apps/$APP_ID.png"

echo "==> Generando AppImage"
"$TOOLS/appimagetool-x86_64.AppImage" "$APPDIR" "$DIST/MicroPhone-x86_64.AppImage"

echo "==> Listo: $DIST/MicroPhone-x86_64.AppImage"
ls -lh "$DIST/MicroPhone-x86_64.AppImage"
