#!/usr/bin/env bash
# Build a flat, relocatable libmpv dylib closure for the Nuvio RD macOS app bundle.
# Run on macOS with otool and install_name_tool. Each copied dylib uses @loader_path/<name>,
# matching the package's adjacent Contents/MacOS layout.
set -euo pipefail

LIBMPV=""
OUTPUT=""
SEARCH=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --libmpv) LIBMPV="$2"; shift 2 ;;
    --output) OUTPUT="$2"; shift 2 ;;
    --search) SEARCH="$2"; shift 2 ;;
    *) echo "stage-macos-runtime: unknown option $1" >&2; exit 2 ;;
  esac
done

[[ -n "$LIBMPV" && -f "$LIBMPV" ]] || { echo "stage-macos-runtime: libmpv not found: $LIBMPV" >&2; exit 1; }
[[ -n "$OUTPUT" ]] || { echo "stage-macos-runtime: --output is required" >&2; exit 2; }
for tool in otool install_name_tool; do
  command -v "$tool" >/dev/null 2>&1 || { echo "stage-macos-runtime: missing $tool" >&2; exit 1; }
done

mkdir -p "$OUTPUT"
PROCESSED=""

is_system() {
  case "$1" in
    /System/Library/*|/usr/lib/*|/Library/Apple/*) return 0 ;;
    *) return 1 ;;
  esac
}

resolve_dep() {
  local dep="$1" context="$2" name dir
  name="$(basename "$dep")"
  if [[ -f "$OUTPUT/$name" ]]; then
    echo "$OUTPUT/$name"
    return 0
  fi
  case "$dep" in
    @rpath/*|@loader_path/*|@executable_path/*)
      local dirs=()
      IFS=':' read -r -a dirs <<< "$SEARCH"
      for dir in "${dirs[@]}" "$context" /opt/homebrew/lib /usr/local/lib /opt/local/lib /opt/local/libexec; do
        if [[ -n "$dir" && -f "$dir/$name" ]]; then
          echo "$dir/$name"
          return 0
        fi
      done
      return 1
      ;;
    *)
      if [[ -f "$dep" ]]; then
        echo "$dep"
        return 0
      fi
      if [[ -f "$context/$name" ]]; then
        echo "$context/$name"
        return 0
      fi
      return 1
      ;;
  esac
}

copy_library() {
  local file="$1" context="$2" name target dep dep_name src
  file="$(cd "$(dirname "$file")" && pwd -P)/$(basename "$file")"
  name="$(basename "$file")"
  target="$OUTPUT/$name"
  case ":$PROCESSED:" in
    *":$name:"*) return 0 ;;
  esac
  PROCESSED="$PROCESSED:$name"
  if [[ "$file" != "$target" ]]; then
    cp -L "$file" "$target"
  fi
  chmod u+w "$target"
  install_name_tool -id "@loader_path/$name" "$target" 2>/dev/null || true
  local deps
  deps="$(otool -L "$target" | tail -n +2 | awk '{print $1}')"
  while IFS= read -r dep; do
    [[ -z "$dep" ]] && continue
    if is_system "$dep"; then
      continue
    fi
    dep_name="$(basename "$dep")"
    if [[ "$dep_name" == "$name" ]]; then
      continue
    fi
    if ! src="$(resolve_dep "$dep" "$context")"; then
      echo "stage-macos-runtime: cannot resolve $dep needed by $name" >&2
      exit 1
    fi
    if [[ ! -f "$OUTPUT/$dep_name" ]]; then
      copy_library "$src" "$(dirname "$src")"
    fi
    install_name_tool -change "$dep" "@loader_path/$dep_name" "$target" 2>/dev/null || true
  done <<< "$deps"
}

copy_library "$LIBMPV" "$(dirname "$LIBMPV")"
echo "Staged $(find "$OUTPUT" -maxdepth 1 -name '*.dylib' | wc -l | tr -d ' ') dylibs in $OUTPUT"
