#!/usr/bin/env bash
# Builds the Windows version of the app from inside WSL (Ubuntu), copies it to
# your Windows user folder, and (with --run) starts it.
#
#   npm run app:windows            # build + copy
#   npm run app:windows -- --run   # build + copy + start it
#
# It always builds the *development* flavour ("Notter Dev"), which has its own
# name and data folder, so it can never touch the real app's data.
set -euo pipefail
cd "$(dirname "$0")/.."

RUN=0
for arg in "$@"; do
  case "$arg" in
    --run) RUN=1 ;;
    *) echo "Unknown option: $arg" >&2; exit 2 ;;
  esac
done

# shellcheck disable=SC1091
source "$HOME/.cargo/env" 2>/dev/null || true
# Microsoft's Windows SDK/CRT libraries are downloaded once and shared here.
export XWIN_CACHE_DIR="${XWIN_CACHE_DIR:-$HOME/.cache/cargo-xwin}"

TARGET=x86_64-pc-windows-msvc
DEV_CONFIG=src-tauri/tauri.dev.conf.json
PRODUCT_NAME=$(node -p "require('./$DEV_CONFIG').productName")

echo "==> Building $PRODUCT_NAME for Windows (this takes a few minutes the first time)…"
npx tauri build --runner cargo-xwin --target "$TARGET" --config "$DEV_CONFIG" --no-bundle

EXE_SRC="target/$TARGET/release/notter.exe"

# Find the Windows user folder, e.g. C:\Users\you -> /mnt/c/Users/you
WIN_HOME=$(wslpath -u "$(cmd.exe /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r')")
DEST_DIR="$WIN_HOME/${PRODUCT_NAME// /}"
DEST_EXE="$DEST_DIR/$PRODUCT_NAME.exe"

# A running copy locks the file, so close it first: politely (it saves your
# note on the way out), and only force it if it hasn't closed after a few seconds.
if tasklist.exe /FI "IMAGENAME eq $PRODUCT_NAME.exe" 2>/dev/null | grep -qi "$PRODUCT_NAME"; then
  echo "==> Closing the running $PRODUCT_NAME…"
  taskkill.exe /IM "$PRODUCT_NAME.exe" >/dev/null 2>&1 || true
  for _ in $(seq 1 20); do
    tasklist.exe /FI "IMAGENAME eq $PRODUCT_NAME.exe" 2>/dev/null | grep -qi "$PRODUCT_NAME" || break
    sleep 0.25
  done
  taskkill.exe /IM "$PRODUCT_NAME.exe" /F >/dev/null 2>&1 || true
fi
mkdir -p "$DEST_DIR"
copied=0
for _ in $(seq 1 20); do
  if cp "$EXE_SRC" "$DEST_EXE" 2>/dev/null; then copied=1; break; fi
  sleep 0.5
done
if [[ $copied != 1 ]]; then
  echo "Couldn't replace $DEST_EXE (is it still open?)" >&2
  exit 1
fi

WIN_EXE=$(wslpath -w "$DEST_EXE")
SIZE=$(du -h "$DEST_EXE" | cut -f1)
echo "==> Windows app ready ($SIZE): $WIN_EXE"

if [[ $RUN == 1 ]]; then
  echo "==> Starting it…"
  (cd "$DEST_DIR" && powershell.exe -NoProfile -Command "Start-Process -FilePath '$WIN_EXE'")
fi
