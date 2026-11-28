# Notter

A calm, fast notes app for Windows, macOS, Linux and Android.
Your notes are plain Markdown (`.md`) files in a normal folder, so you can open,
back up, or move them with any other program.

> **Status:** in development, Milestone 1 of 8 (app skeleton).
> The full plan is in [docs/SPEC.md](docs/SPEC.md).

---

## Using it

### Try the current development version on Windows

The development version is called **Notter Dev**. It has its own name and its own
data folder, so it can never touch the real app's notes.

1. Open File Explorer.
2. Go to your user folder (`C:\Users\<your name>`) and open the **NotterDev** folder.
3. Double-click **Notter Dev.exe**.

### Installing the real app

Installers for every platform (Windows, macOS, Linux, Android) arrive in
Milestone 7, together with plain-English steps for each one.

---

## For developers

### How it's built

| Part | Technology | Where |
|---|---|---|
| App shell (windows, installers, Android) | [Tauri 2](https://v2.tauri.app) | `src-tauri/` |
| Screens and editor | Svelte 5 + TypeScript + Vite | `src/` |
| Notes storage, search, sync, math | Rust library `notter-core` (no UI code) | `crates/notter-core/` |
| App icon source | SVG | `assets/icon.svg` |
| Requirements | | `docs/SPEC.md` |

### One-time setup (Ubuntu, including WSL on Windows)

```sh
# System libraries for building the Linux app, plus tools to build the Windows app
sudo apt update
sudo apt install -y libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev \
  libssl-dev libayatana-appindicator3-dev librsvg2-dev pkg-config nsis lld llvm clang

# Rust, plus the Windows target and cross-compile helper
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
rustup target add x86_64-pc-windows-msvc
cargo install --locked cargo-xwin

# Node.js 22+ must be installed. Then, in this folder:
npm install
```

### Everyday commands

| Command | What it does |
|---|---|
| `npm run app:dev` | Runs **Notter Dev** with live reload (Linux window; under WSL it appears on the Windows desktop) |
| `npm run app:windows -- --run` | Builds the Windows `.exe` from Linux/WSL, copies it to `C:\Users\<you>\NotterDev\`, and starts it |
| `npm run test:core` | Runs the Rust core tests |
| `npm run check` | Type-checks the frontend |
| `npm run icons` | Regenerates every icon size from `assets/icon.svg` |

### Renaming the app

The name lives in one place: `productName` in `src-tauri/tauri.conf.json`
(the development name is in `src-tauri/tauri.dev.conf.json`). The window title and
the name shown in the app come from it automatically.
Never change `identifier` after the first real release: it decides where the
app keeps its data and lets updates install over the old version.
