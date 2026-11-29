#!/usr/bin/env bash
# Makes the sky-blue "Notter Dev" icons (run by `npm run icons`), so the test app
# never looks like the real Notter:
#   src-tauri/icons/dev/                    computer (used by tauri.dev.conf.json)
#   src-tauri/gen/android/app/dev-res/      Android (test builds only, see scripts/android-build.sh)
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=src-tauri/icons/dev
RES=src-tauri/gen/android/app/dev-res
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

npx tauri icon assets/icon-dev.svg -o "$TMP/full" >/dev/null 2>&1
npx tauri icon assets/icon-dev-android-foreground.svg -o "$TMP/fg" >/dev/null 2>&1

mkdir -p "$OUT"
for f in 32x32.png 64x64.png 128x128.png 128x128@2x.png icon.png icon.icns icon.ico; do
  cp "$TMP/full/$f" "$OUT/$f"
done

for d in mdpi hdpi xhdpi xxhdpi xxxhdpi; do
  mkdir -p "$RES/mipmap-$d"
  cp "$TMP/full/android/mipmap-$d/ic_launcher.png" "$RES/mipmap-$d/ic_launcher_dev.png"
  cp "$TMP/full/android/mipmap-$d/ic_launcher_round.png" "$RES/mipmap-$d/ic_launcher_dev_round.png"
  cp "$TMP/fg/android/mipmap-$d/ic_launcher_foreground.png" "$RES/mipmap-$d/ic_launcher_dev_foreground.png"
done
echo "Notter Dev icons updated."
