#!/usr/bin/env bash
# Build a Linux AppImage from an existing Nuvio RD binary and optional Usenet sidecar.
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)"
VERSION="${VERSION:-$(python3 -c 'import tomllib, sys; print(tomllib.loads(open(sys.argv[1]).read())["package"]["version"])' "$ROOT/apps/desktop-gpui/Cargo.toml")}"
ARCH="${ARCH:-$(uname -m)}"
BIN="${BINARY:-$ROOT/apps/desktop-gpui/target/dist/nuvio-gpui}"
ENGINE="${ENGINE:-}"
OUT="${OUT:-$ROOT/dist}"
TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
ICON="$ROOT/apps/desktop-gpui/assets/icons/icon.png"
APP_ID="io.github.haaihond.NuvioRs"

[[ -x "$BIN" ]] || { echo "error: Nuvio RD binary not found: $BIN" >&2; exit 1; }
[[ -f "$ICON" ]] || { echo "error: icon not found: $ICON" >&2; exit 1; }
[[ -n "$TOOL" ]] || { echo "error: appimagetool not found (set APPIMAGETOOL or install it)" >&2; exit 1; }
if [[ -z "$ENGINE" ]]; then
  for candidate in \
    "$ROOT/apps/desktop-gpui/target/dist/nuvio-usenet" \
    "$ROOT/apps/desktop-gpui/target/dist/binaries/nuvio-usenet" \
    "$ROOT/apps/desktop-gpui/target/debug/binaries/nuvio-usenet"; do
    [[ -x "$candidate" ]] && { ENGINE="$candidate"; break; }
  done
fi
if [[ -n "$ENGINE" && ! -x "$ENGINE" ]]; then
  echo "error: Usenet engine not found or not executable: $ENGINE" >&2; exit 1
fi

APPDIR="$(mktemp -d "${TMPDIR:-/tmp}/nuvio-rd-appimage.XXXXXX")"
trap 'rm -rf -- "$APPDIR"' EXIT
APP="$APPDIR/NuvioRD.AppDir"
mkdir -p "$APP/usr/bin" "$APP/usr/share/applications" \
  "$APP/usr/share/icons/hicolor/512x512/apps" "$APP/usr/share/doc/nuvio-rd"

install -m 0755 "$BIN" "$APP/usr/bin/nuvio-rd"
if [[ -n "$ENGINE" ]]; then
  install -m 0755 "$ENGINE" "$APP/usr/bin/nuvio-usenet"
  echo "Bundled Usenet engine: $ENGINE"
else
  echo "warning: nuvio-usenet was not found; Built-in Usenet will need an engine" >&2
fi
install -m 0644 "$ICON" "$APP/$APP_ID.png"
install -m 0644 "$ICON" "$APP/usr/share/icons/hicolor/512x512/apps/$APP_ID.png"
install -m 0644 "$ROOT/LICENSE" "$APP/usr/share/doc/nuvio-rd/copyright"
cat > "$APP/$APP_ID.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Nuvio RD
Comment=Browse and play media
Exec=nuvio-rd %f
Icon=$APP_ID
Terminal=false
Categories=AudioVideo;Video;Player;
MimeType=video/mp4;video/x-matroska;video/webm;
EOF
cp "$APP/$APP_ID.desktop" "$APP/usr/share/applications/$APP_ID.desktop"
cat > "$APP/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$HERE/usr/bin/nuvio-rd" "$@"
RUN
chmod 0755 "$APP/AppRun"

mkdir -p "$OUT"
DEST="$OUT/NuvioRD-${VERSION}-${ARCH}.AppImage"
mkdir -p "$APPDIR/out"
case "$ARCH" in
  x86_64|aarch64|armhf|i686) APPIMAGE_ARCH="$ARCH" ;;
  amd64) APPIMAGE_ARCH="x86_64" ;;
  arm64) APPIMAGE_ARCH="aarch64" ;;
  *) APPIMAGE_ARCH="$ARCH" ;;
esac
ARCH="$APPIMAGE_ARCH" "$TOOL" --no-appstream "$APP" "$APPDIR/out/NuvioRD.AppImage"
mv "$APPDIR/out/NuvioRD.AppImage" "$DEST"
chmod 0755 "$DEST"
echo "built $DEST"
