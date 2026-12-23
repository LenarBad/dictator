#!/usr/bin/env bash
# Package a built Dictator.app into a standard macOS install DMG.
#
# The DMG contains the app plus a drop-target for /Applications, so the user
# drags the app onto it and it installs into /Applications (the standard Mac
# pattern). Prefers create-dmg for the branded layout/background; falls back to
# plain hdiutil when create-dmg is not installed (functional, unstyled).
#
# Usage: bash scripts/package-macos-dmg.sh [output.dmg]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DESKTOP="$ROOT/desktop"
ENTITLEMENTS="$DESKTOP/src-tauri/Entitlements.plist"
OUT="${1:-$ROOT/Dictator-macos-aarch64.dmg}"
BACKGROUND="$ROOT/scripts/assets/dmg-background.png"
VOLNAME="Dictator"

find_app() {
  local candidate
  for candidate in \
    "$DESKTOP/src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Dictator.app" \
    "$DESKTOP/src-tauri/target/release/bundle/macos/Dictator.app" \
    "${CARGO_TARGET_DIR:-/tmp/does-not-exist}/aarch64-apple-darwin/release/bundle/macos/Dictator.app" \
    "${CARGO_TARGET_DIR:-/tmp/does-not-exist}/release/bundle/macos/Dictator.app"
  do
    if [[ -d "$candidate" ]]; then
      echo "$candidate"
      return 0
    fi
  done
  local newest="" newest_m=0
  while IFS= read -r candidate; do
    local mtime
    mtime=$(stat -f %m "$candidate")
    if (( mtime >= newest_m )); then
      newest_m=$mtime
      newest=$candidate
    fi
  done < <(find "$DESKTOP/src-tauri/target" "${CARGO_TARGET_DIR:-/tmp/does-not-exist}" "$ROOT/target" \
    -path '*/bundle/macos/Dictator.app' -type d 2>/dev/null || true)
  if [[ -n "$newest" && -d "$newest" ]]; then
    echo "$newest"
    return 0
  fi
  return 1
}

APP="$(find_app)" || {
  echo "package-macos-dmg: Dictator.app not found; run tauri build first" >&2
  exit 1
}

# Re-apply the ad-hoc signature + runtime entitlements, mirroring package-macos-zip.sh.
if [[ -f "$ENTITLEMENTS" ]]; then
  codesign --force --sign - --options runtime --entitlements "$ENTITLEMENTS" --timestamp=none "$APP"
else
  codesign --force --sign - --options runtime --timestamp=none "$APP"
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
ditto "$APP" "$STAGE/Dictator.app"

rm -f "$OUT"

if command -v create-dmg >/dev/null 2>&1; then
  echo "package-macos-dmg: using create-dmg"
  bg_args=()
  if [[ -f "$BACKGROUND" ]]; then
    bg_args=(--background "$BACKGROUND" --window-size 660 400)
  fi
  create-dmg \
    --volname "$VOLNAME" \
    --format UDZO \
    "${bg_args[@]}" \
    --icon-size 96 \
    --icon "Dictator.app" 170 200 \
    --app-drop-link 490 200 \
    "$OUT" "$STAGE"
else
  echo "package-macos-dmg: create-dmg not found; falling back to hdiutil (unstyled DMG)" >&2
  ln -s /Applications "$STAGE/Applications"
  hdiutil create -srcfolder "$STAGE" -volname "$VOLNAME" -format UDZO -ov "$OUT" >/dev/null
fi

# Verify the artifact: it must mount and contain the app plus an /Applications target.
ATT="$(hdiutil attach "$OUT" -nobrowse -readonly)"
MPT="$(printf '%s\n' "$ATT" | tail -n 1 | awk '{print $NF}')"
cleanup() { hdiutil detach "$MPT" >/dev/null 2>&1 || true; }
trap 'cleanup; rm -rf "$STAGE"' EXIT

if [[ ! -d "$MPT/Dictator.app" ]]; then
  echo "package-macos-dmg: verification failed: $MPT/Dictator.app missing" >&2
  exit 1
fi
if [[ ! -e "$MPT/Applications" ]]; then
  echo "package-macos-dmg: verification failed: no /Applications drop-target in $MPT" >&2
  exit 1
fi
cleanup
trap - EXIT

echo "package-macos-dmg: $(du -sh "$OUT" | awk '{print $1}') $OUT"
echo "package-macos-dmg: from $APP"