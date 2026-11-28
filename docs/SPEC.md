# Notter — product spec

This is the owner's original brief, kept verbatim (except filled-in placeholders)
so every future work session builds against the same requirements.

- App name: **Notter** (single source: `productName` in `src-tauri/tauri.conf.json`)
- Owner's main computer: **Windows** (development happens in WSL Ubuntu on it).
  Also has: a Mac, a Linux machine, an Android phone.
- The owner is not a programmer: all code and commands are done for them, with
  plain-English, click-by-click test steps after each milestone.

---

## How to work with the owner
- Work in milestones (listed at the bottom). After each one, stop and report: what was built, exactly how to test it (click by click), and any known issues. Wait for OK before continuing.
- Before any step the owner must do (installers, accounts, Android Studio), explain what it does and why, one step at a time.
- Never ask the owner to edit code by hand. If something breaks, they paste the error and we fix it.
- Use git from the start and commit after every working step.
- During development, never touch the real notes folder; use a separate test folder.
- Prefer a few well-maintained libraries over many small ones. Check current versions and docs before using an API.
- Keep a README.md with plain-English build and install instructions.

## What we're building
An Apple Notes–style app: simple, calm, very fast. One codebase that runs on Windows, macOS, Linux and Android (keep iOS possible later). Free sync between devices. Notes stay plain files that can be downloaded, backed up, and later connected to an AI/LLM.

## Tech stack
- Tauri 2 (latest stable 2.x) for desktop and Android.
- Rust core: file storage, search index, sync, math.
- Frontend: Svelte 5 + TypeScript + Vite. No heavy UI framework.
- Editor: TipTap (ProseMirror) loading and saving Markdown. Round-trip tests so opening and saving a note never changes it unexpectedly.
- Search index: SQLite (rusqlite, bundled) with FTS5 and the trigram tokenizer so partial words match.
- Math: the fend-core crate.
- Sync storage: the object_store crate (S3-compatible and WebDAV/HTTP).
- 3-way text merge: the diffy crate (or equivalent).
- File watching: the notify crate.

## Storage format (most important rule)
The notes folder is the single source of truth. Everything else (search index, caches) can be deleted and rebuilt from it.
- One note = one Markdown (.md) file. Folders in the app = real subfolders on disk.
- Filenames follow the note title (safe characters, de-duplicated). Each file starts with small YAML front matter: id (ULID), created, updated, pinned. The app tracks notes by id, not filename, so renames are safe.
- Images/attachments go in an "_attachments" folder, linked with relative Markdown links.
- Deleted notes move to a ".trash" folder (shown as "Recently Deleted") and are removed permanently after 30 days.
- The search index and settings live in the app's data folder, never inside the notes folder.
- If another program (a text editor, or an AI tool later) changes the files, the app notices within a second and updates.
- Desktop: the user chooses the notes folder location, plus a "Show notes folder" button. Android: notes live in app storage. All platforms: "Export everything as .zip" (share sheet on Android) and "Import a folder of .md files".

## UI (Apple Notes–like, but no Apple icons, names or assets)
- Desktop: three panes. Sidebar (All Notes, folders with nesting, Recently Deleted), note list, editor. Sidebar and list can collapse.
- Note list: pinned notes on top, then grouped by Today / Previous 7 Days / Previous 30 Days / by month. Each row shows title, date and a one-line preview. Virtualized so 10,000 notes scroll smoothly.
- The first line of a note is its title, shown large and bold.
- Formatting bar: Title, Heading, Subheading, Body, Monospaced; bold, italic, underline, strikethrough; bulleted, numbered and dashed lists; checklists with round tick circles; tables; links; paste or drag in images.
- Autosave (no save button), undo/redo.
- Light/dark mode following the system, system fonts, one warm accent colour (changeable), subtle animations.
- Android/narrow screens: one pane at a time with slide navigation, a floating "new note" button, swipe a note to pin or delete, back gesture works.
- Shortcuts (Ctrl on Windows/Linux, Cmd on Mac): +N new note, +F find in note, +Shift+F search all notes, +Shift+L checklist.

## Search
- Search box above the note list. Results update on every keystroke, match title and body, ignore case and accents, and highlight matches in the list and in the open note.
- Ranking: title matches first, then most recently edited.

## Math (like "Math Notes")
- In any note, a line ending in "=" shows its result as light grey "ghost" text after the "=". Tab accepts it (writes it into the note); otherwise it stays live and updates while editing.
- Variables work top to bottom within a note: "rent = 1450", "food = 600", then "rent + food =" shows 2050.
- Units and conversions ("5 km to miles ="), percentages ("15% of 80 ="), and common functions. Currency conversion optional: daily rates from a free source, cached, still working offline with the last known rates.
- Ghost results are editor decorations only; the Markdown file changes only when a result is accepted.
- Evaluation runs in Rust, debounced, and must never make typing lag. Errors appear subtly or not at all.
- A toggle to turn math off globally or per note.

## Sync (free, no server to run)
- Settings → Sync: choose (1) S3-compatible storage, defaulting to Cloudflare R2 (endpoint, bucket, access key, secret key), or (2) WebDAV (URL, username, password). "Test connection" button and step-by-step help text for creating a free Cloudflare R2 bucket and API token.
- Credentials stored securely (OS keychain on desktop, Android Keystore on Android).
- The remote copy mirrors the notes folder as plain .md files (downloadable straight from the bucket), plus a small manifest tracking ids, hashes and timestamps.
- Keep a local "base" copy of each note as of the last sync. When the same note changed on two devices, do a 3-way merge. If it can't merge cleanly, keep both: the original and "Title (conflict – DeviceName – date)". Never silently lose text.
- Deletions sync as moves to Recently Deleted, never instant permanent deletes.
- Sync on launch, a few seconds after edits, every 60 seconds while open, when the app goes to the background or closes, and via a "Sync now" button. Tiny status: synced / syncing / offline / error (click for details).
- Works fully offline; changes queue and sync later.
- Optional end-to-end encryption toggle, OFF by default so the bucket stays readable. When ON: passphrase → Argon2id key → XChaCha20-Poly1305. Explain clearly that the remote copy then can't be read without the app.
- Automated tests with a fake local storage backend for: edits on two devices, edit vs delete, rename on one device + edit on another, new notes on both, a device offline for a week, an interrupted sync.

## Speed targets (script generates 10,000 fake notes and measures)
- Desktop cold start to usable: under 1 second.
- Open a note: under 50 ms. Search results: under 30 ms.
- Typing never stutters; indexing, sync and math never run on the UI thread.
- Small installer (aim for under 15 MB on desktop).

## Building and installing
- GitHub repository (private). A GitHub Actions workflow (tauri-action) that, on a pushed version tag, builds Windows .msi/.exe, macOS universal .dmg, Linux .AppImage and .deb, and a signed Android .apk, all attached to a GitHub Release.
- Walk the owner through creating the Android signing key once, saving it as GitHub secrets, and backing it up (if lost, the app can't be updated on the phone).
- No paid code signing. Plain-English install steps for unsigned apps on each OS in the README.
- Desktop auto-update via the Tauri updater plugin using GitHub Releases.

## Milestones (stop after each one)
1. Setup: install what's needed on the main computer; a blank app window opens.
2. Local notes: storage format, three-pane UI, editor, autosave, folders, pin, Recently Deleted.
3. Search + file watching + the 10,000-note speed test.
4. Math notes.
5. Sync (R2 + WebDAV) with all sync tests passing; test with two desktop copies.
6. Android: build, mobile layout, install on the phone, sync with desktop.
7. GitHub Actions releases for every platform + auto-update.
8. Polish: shortcuts, settings, import/export, animations, accessibility, README.

## Later (do NOT build now; just don't make it hard)
- Connecting an AI/LLM to the notes (e.g., an MCP server that reads the notes folder, or local embeddings for semantic search).
- iPhone app, note locking, sharing.
