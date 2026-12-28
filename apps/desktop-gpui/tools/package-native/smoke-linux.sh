#!/usr/bin/env bash
# Examine an existing package and run only argument parsing / known no-display behavior.
set -euo pipefail
if (( $# < 2 || $# > 3 )) || [[ "${3:-}" != "" && "${3:-}" != "--dpkg-unpack" ]]; then
  echo "Usage: $0 PACKAGE.deb INPUT-BINARY [--dpkg-unpack]" >&2
  exit 2
fi
package="$(realpath -e -- "$1")"
input="$(realpath -e -- "$2")"
base="$(mktemp -d)"
trap 'rm -rf -- "$base"' EXIT
root="$base/root"
dpkg-deb --extract "$package" "$root"
dpkg-deb --control "$package" "$base/control"
test "$(dpkg-deb --field "$package" Package)" = "nuvio-rd"
deps="$(dpkg-deb --field "$package" Depends)"
grep -Eq 'libc6 \(>= [0-9.]+' <<<"$deps"
grep -Fq 'libmpv2' <<<"$deps"
test -f "$base/control/control"
test ! -L "$base/control/control"
test -z "$(find "$base/control" -mindepth 1 ! -name control -print -quit)"
app="$root/usr/bin/nuvio-rd"
cmp "$input" "$app"
test -x "$app"
entry="$root/usr/share/applications/io.github.haaihond.NuvioRs.desktop"
test -f "$root/usr/share/icons/hicolor/512x512/apps/io.github.haaihond.NuvioRs.png"
test -s "$root/usr/share/doc/nuvio-rd/copyright"
desktop-file-validate "$root"/usr/share/applications/*.desktop
grep -Fxq 'Name=Nuvio RD' "$entry"
grep -Fxq 'Exec=nuvio-rd %f' "$entry"
test -z "$(find "$root" -type l -print -quit)"
while IFS= read -r file; do
  case "$file" in
    "$root/usr/bin/nuvio-rd"|\
    "$root/usr/bin/nuvio-usenet"|\
    "$root/usr/share/applications/io.github.haaihond.NuvioRs.desktop"|\
    "$root/usr/share/applications/io.github.haaihond.NuvioRs.url.desktop"|\
    "$root/usr/share/doc/nuvio-rd/copyright"|\
    "$root/usr/share/icons/hicolor/512x512/apps/io.github.haaihond.NuvioRs.png") ;;
    *) echo "Unexpected packaged file: $file" >&2; exit 1 ;;
  esac
done < <(find "$root" -type f)
if [[ "$(dpkg-deb --field "$package" Architecture)" != "$(dpkg --print-architecture)" ]]; then
  echo "Package contents and input hash passed; execution not tested on this architecture."
  exit 0
fi
# Optional: real package ownership rules require root or the operator's fakeroot wrapper.
# Even then, point every dpkg database/log/root at the new disposable directory.
if [[ "${3:-}" == "--dpkg-unpack" ]]; then
  install="$base/installation"
  adm="$install/var/lib/dpkg"
  mkdir -p "$adm" "$install/var/log"
  dpkg --root="$install" --log="$install/var/log/dpkg.log" --force-not-root --unpack "$package"
  test "$(dpkg-query --admindir="$adm" -W -f='${db:Status-Status}' nuvio-rd)" = unpacked
  cmp "$input" "$install/usr/bin/nuvio-rd"
  dpkg --root="$install" --log="$install/var/log/dpkg.log" --force-not-root --remove nuvio-rd
  test ! -e "$install/usr/bin/nuvio-rd"
  echo "Disposable dpkg unpack/remove passed."
fi
mkdir "$base/home" "$base/config" "$base/cache" "$base/data" "$base/runtime"
clean=(env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DBUS_SESSION_BUS_ADDRESS -u NUVIO_LIBMPV_PATH
  "HOME=$base/home" "XDG_CONFIG_HOME=$base/config" "XDG_CACHE_HOME=$base/cache"
  "XDG_DATA_HOME=$base/data" "XDG_RUNTIME_DIR=$base/runtime")
"${clean[@]}" "$app" --help | grep -q '^nuvio-rd'
status=0
"${clean[@]}" "$app" >"$base/no-display.log" 2>&1 || status=$?
test "$status" -eq 1
grep -Eq '^Nuvio( RD)? needs an X11 or Wayland display\.$' "$base/no-display.log"
test -z "$(find "$base/config" "$base/data" -type f -print -quit)"
sha256sum "$package" "$app"
echo "Verified extract, exact binary identity, desktop metadata, isolation, help and no-display failure."
