#!/usr/bin/env bash
# Builds the Android app (APK) from WSL/Linux and copies it to your Windows user
# folder (NotterDev\Notter.apk) so you can move it to your phone.
#
#   npm run app:android
#
# Needs: JDK + Android SDK/NDK in ~/android (see README → Developer setup).
set -euo pipefail
cd "$(dirname "$0")/.."

export JAVA_HOME="${JAVA_HOME:-$HOME/android/jdk}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/android/sdk}"
export NDK_HOME="${NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
export PATH="$JAVA_HOME/bin:$PATH"
# shellcheck disable=SC1091
source "$HOME/.cargo/env" 2>/dev/null || true

if [[ ! -f src-tauri/gen/android/keystore.properties ]]; then
  echo "Note: no signing key configured (src-tauri/gen/android/keystore.properties) - the APK will be unsigned."
fi

npx tauri android build --apk --target aarch64 "$@"

APK=$(ls -t src-tauri/gen/android/app/build/outputs/apk/universal/release/*.apk | head -1)
echo "==> Built: $APK ($(du -h "$APK" | cut -f1))"

if command -v cmd.exe >/dev/null 2>&1; then
  WIN_HOME=$(wslpath -u "$(cmd.exe /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r')")
  mkdir -p "$WIN_HOME/NotterDev"
  cp "$APK" "$WIN_HOME/NotterDev/Notter.apk"
  echo "==> Copied to $(wslpath -w "$WIN_HOME/NotterDev/Notter.apk")"
fi
