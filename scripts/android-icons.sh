#!/usr/bin/env bash
# Copies the app icon into the Android project (run by `npm run icons`).
# Android uses an adaptive icon: the page from assets/icon-android-foreground.svg
# on the orange gradient in res/drawable/ic_launcher_bg_gradient.xml.
set -euo pipefail
cd "$(dirname "$0")/.."
RES=src-tauri/gen/android/app/src/main/res
TMP=$(mktemp -d)
npx tauri icon assets/icon-android-foreground.svg -o "$TMP" >/dev/null
for d in mdpi hdpi xhdpi xxhdpi xxxhdpi; do
  cp "src-tauri/icons/android/mipmap-$d/ic_launcher.png" "$RES/mipmap-$d/ic_launcher.png"
  cp "src-tauri/icons/android/mipmap-$d/ic_launcher_round.png" "$RES/mipmap-$d/ic_launcher_round.png"
  cp "$TMP/android/mipmap-$d/ic_launcher_foreground.png" "$RES/mipmap-$d/ic_launcher_foreground.png"
done
rm -rf "$TMP"
echo "Android icons updated."
