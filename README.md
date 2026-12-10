# Notter

A calm, fast notes app for Windows, macOS, Linux and Android.

- **Your notes are plain files.** Every note is a Markdown (`.md`) file in a normal
  folder. Folders in the app are real folders on disk. You can open, back up or move
  them with any other program, and later point an AI tool at the same folder.
- **Fast.** Opens instantly, searches 10,000 notes in about 15 ms, and never makes
  typing lag (see [docs/PERFORMANCE.md](docs/PERFORMANCE.md)).
- **Math notes.** End a line with `=` and the answer appears in light grey. Press Tab to keep it.
- **Free sync** between your devices through your own storage (Cloudflare R2 or WebDAV), with
  optional end-to-end encryption.

The full product spec is in [docs/SPEC.md](docs/SPEC.md). Speed measurements are in
[docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## What's in each version

✅ works · — not on this device · *Mac* = Apple Silicon and Intel · *Linux* = AppImage, .deb and .rpm

| Feature | Since | Windows | Mac | Linux | Android |
|---|:-:|:-:|:-:|:-:|:-:|
| Notes are plain Markdown files in normal folders | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Choose where your notes folder is | 0.1 | ✅ | ✅ | ✅ | ✅ inside Notter, or `Documents/Notter` where other apps can see them (0.6.1, Android 11 or newer) |
| Editor: titles, headings, lists, checklists, tables, images, code | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Instant search across all notes | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Math notes (`=` shows the answer; units, %, currencies) | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Folders, pinned notes, Recently Deleted (30 days) | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Free sync through your own storage, optional end-to-end encryption | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Light and dark appearance | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Export everything as .zip, import a folder of .md files | 0.1 | ✅ | ✅ | ✅ | ✅ |
| Swipe a note to pin or delete it | 0.1 | — | — | — | ✅ |
| Automatic updates | 0.1 | ✅ | ✅ | ✅ (AppImage) | — (install the new .apk; since 0.6.1 Notter tells you when there is one) |
| Locked notes (password, encrypted in the file) | 0.2 | ✅ | ✅ | ✅ | ✅ |
| Locked notes: pictures and files encrypted too, only a short title readable | 0.6 | ✅ | ✅ | ✅ | ✅ |
| `/` commands (date, time, table, …) and your own snippets | 0.2 | ✅ | ✅ | ✅ | ✅ |
| Outline of a note's headings | 0.2 | ✅ | ✅ | ✅ | ✅ |
| Back / Forward between notes | 0.2 | ✅ keys, mouse buttons | ✅ keys | ✅ keys, mouse buttons | ✅ back gesture |
| Ctrl+/ list of every command and shortcut | 0.2 | ✅ | ✅ | ✅ | ✅ ••• → All Commands (0.6.1) |
| Ctrl+A grows: paragraph → note → everything | 0.2 | ✅ | ✅ | ✅ | — (needs a keyboard) |
| Share: copy, save as .md / .txt / web page, print or PDF | 0.2 | ✅ | ✅ | ✅ | ✅ share sheet; print or PDF since 0.6.1 |
| Duplicate a note, folder colours, sort options, folder path above notes | 0.2 | ✅ | ✅ | ✅ | ✅ |
| AI connection add-on (Claude desktop app, Claude Code) | 0.2 | ✅ | ✅ | ✅ Claude Code | — |
| Progress bar while a big folder loads | 0.2 | ✅ | ✅ | ✅ | ✅ |
| `[[Links]]` between notes, "Linked from", links follow renames | 0.3 | ✅ | ✅ | ✅ | ✅ |
| `#tags` with a Tags list in the sidebar | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Version history; recover notes deleted permanently | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Quick Note from anywhere | 0.3 | ✅ Ctrl+Alt+N | ✅ ⌥⌘N | ✅ Ctrl+Alt+N | ✅ Share → Notter |
| Keep running in the tray / menu bar, open at sign-in | 0.3 | ✅ | ✅ | ✅ (if the desktop has a tray) | — |
| Sync while Notter is closed | 0.6.1 | ✅ in the tray | ✅ in the menu bar | ✅ in the tray | ✅ about every 30 minutes |
| Search filters (`in:`, `#tag`, `is:`, `has:`, `edited:` …) and recent searches | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Smart search by meaning (optional 31 MB download) | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Select several notes, then move / pin / delete them | 0.3 | ✅ | ✅ | ✅ | ✅ press and hold → Select (0.6.1) |
| Favourite folders | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Text size, font, line width, zoom | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Attach any file (PDF, document, …); click or tap to open it | 0.3 | ✅ | ✅ | ✅ | ✅ |
| CSV files: view, sort and filter big ones; small ones become a table | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Add and delete table rows and columns (table button, right-click, `/row`, `/column`) | 0.3 | ✅ | ✅ | ✅ | ✅ table button |
| Wide tables scroll sideways | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Click or tap a math result to keep it (phones have no Tab key) | 0.3 | ✅ | ✅ | ✅ | ✅ |
| Today's Note: one note per day, opened with one key | 0.4 | ✅ Ctrl+D | ✅ ⌘D | ✅ Ctrl+D | ✅ sidebar button |
| Templates (`{date}`, `{title}`, `{cursor}` …) and a template per folder | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Back up all notes, or one folder, as a .zip | 0.4 | ✅ | ✅ | ✅ | ✅ share sheet |
| Print a whole folder, or save it as one PDF | 0.4 | ✅ | ✅ | ✅ | ✅ (0.6.1) |
| Word count (words, characters, reading time; also for selected text) | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Columns inside a note (`/columns`, `/columns3`); one under the other on narrow screens | 0.4 | ✅ | ✅ | ✅ | ✅ stacked |
| Callout boxes: note, tip, important, warning, caution (`/callout`, `/tip`, …; GitHub/Obsidian format) | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Fold a heading's section with the arrow beside it (remembered on this device) | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Highlighter and text colour (marker button, Ctrl+Shift+H) | 0.4 | ✅ | ✅ | ✅ | ✅ marker button |
| Sketches: draw with pen, marker or finger (`/sketch`), edit them again later | 0.4 | ✅ | ✅ | ✅ | ✅ |
| LaTeX formulas, `$x^2$` and `$$ … $$` (optional 0.6 MB download) | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Mermaid diagrams in ` ```mermaid ` code blocks (optional 3.6 MB download) | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Reminders in notes (`/remind`, `⏰ 2026-12-01 09:00`), a Reminders list, `has:reminder` | 0.4 | ✅ | ✅ | ✅ | ✅ |
| Reminder notifications | 0.4 | ✅ while Notter runs (also in the tray) | ✅ while Notter runs (also in the menu bar) | ✅ while Notter runs | ✅ also when Notter is closed |
| Countdowns (`/countdown`, `⏳ 2026-12-25` shows "in 26 days") | 0.4 | ✅ | ✅ | ✅ | ✅ |
| More note fonts: Inter, Easy to Read, Lora, Handwriting, and a Rounded font on every device (built in, 0.75 MB) | 0.5 | ✅ | ✅ | ✅ | ✅ |
| Copy as Markdown: the selected text, or the whole note exactly as it is in its file (Ctrl+Shift+C) | 0.5 | ✅ | ✅ ⌘⇧C | ✅ | ✅ ••• menu |
| Open a note in its own window, or two notes side by side (double-click a note) | 0.5 | ✅ | ✅ | ✅ | — (one screen at a time) |
| Sort a table by a column, A→Z or Z→A (table button, right-click, `/sortaz`, `/sortza`) | 0.5 | ✅ | ✅ | ✅ | ✅ table button |
| Tidy a checklist: move checked items to the bottom, uncheck all, check all, delete checked items (••• menu, `/movechecked`, `/uncheckall`, …) | 0.5 | ✅ | ✅ | ✅ | ✅ |
| Resize pictures and sketches by dragging a corner; the size is saved in the note | 0.5 | ✅ | ✅ | ✅ | ✅ |
| Find and Replace in a note (keeps bold, links and colours) | 0.5 | ✅ Ctrl+H | ✅ ⌘⌥F | ✅ Ctrl+H | ✅ arrow on the find bar |
| Move lines, list items, table rows and whole sections up and down | 0.5 | ✅ Alt+↑ / Alt+↓ | ✅ ⌥↑ / ⌥↓ | ✅ Alt+↑ / Alt+↓ | ✅ ••• → All Commands (0.6.1) |
| Several cursors: type, delete or paste in many places at once | 0.5 | ✅ Alt+click, Ctrl+Alt+↑ / ↓, Ctrl+Shift+D | ✅ ⌥-click, ⌥⌘↑ / ↓, ⌘⇧D | ✅ Alt+click, Ctrl+Alt+↑ / ↓, Ctrl+Shift+D | — (needs a keyboard) |
| Pasted web links show the page's title (Google Maps links: "📍 place name") | 0.5 | ✅ | ✅ | ✅ | ✅ |
| Emoji picker: type `:` and a name (`:pin`, `:beach`), or `/emoji` | 0.5 | ✅ | ✅ | ✅ | ✅ |
| Home-screen widgets: a notes list (pinned, recent or one folder) and quick buttons | 0.5 | — | — | — | ✅ |
| Close the note: press Esc twice | 0.5 | ✅ | ✅ | ✅ | ✅ with a keyboard |
| Safety check: links open only documents, pictures, audio and video; notes, old versions and saved web pages can't run anything | 0.5 | ✅ | ✅ | ✅ | ✅ |
| Stays clear of the status bar, the navigation bar or buttons and the keyboard (also on its side); their icons stay readable in light and dark mode | 0.6 | — | — | — | ✅ |
| Locked notes: no screenshots or recent-apps preview while one is open; they lock again after a minute away | 0.6 | — | — | — | ✅ |
| Phone backups take only your notes, not settings, passwords or history | 0.6 | — | — | — | ✅ |
| Sync asks before deleting many notes ("Sync wants to delete 143 notes: Delete them / Keep my notes") | 0.6 | ✅ | ✅ | ✅ | ✅ |
| Sync safety: encrypted sync refuses old copies of notes, a note deleted for good elsewhere goes to Recently Deleted here, 12-character passphrases for new encrypted storage | 0.6 | ✅ | ✅ | ✅ | ✅ |
| More safety: folders and save places are picked only in Notter's own dialogs, each window can do only what it needs, shortcuts (links) inside the notes folder are never followed, notes over 10 MB are left alone, and deleted text is wiped from Notter's own files | 0.6 | ✅ | ✅ | ✅ | ✅ |
| Folder colours sync to your other devices (before, each device had its own) | 0.6.1 | ✅ | ✅ | ✅ | ✅ |
| Undo and Redo buttons on phones (right end of the formatting bar) | 0.6.1 | — (on the toolbar already) | — | — | ✅ |
| Move a folder into another folder from its menu (**Move to…**), not only by dragging | 0.6.1 | ✅ | ✅ | ✅ | ✅ |
| A new version is offered when Notter starts (**Update Now** on computers, **Download** on phones) | 0.6.1 | ✅ | ✅ | ✅ (AppImage) | ✅ |
| Hide a folder's notes from All Notes (folder menu → **Hide from All Notes**; synced) | 0.6.2 | ✅ | ✅ | ✅ | ✅ |
| Simpler formatting bar: the list types behind one button, tables / links / pictures / files / sketches behind **+** (Settings → Editor → Formatting bar → **Every button** brings the old bar back) | 0.6.2 | ✅ | ✅ | ✅ | ✅ |
| Claude (AI add-on) sets real reminders and countdowns (date pills that notify), knows every **/** command's format, lists reminders, moves and pins notes | 0.6.2 | ✅ | ✅ | ✅ | — |
| Security fixes from a fourth review: crafted notes can't freeze Notter, updates must be signed for their version, Android Share can't be tricked into copying a locked note, and more (see the release notes) | 0.6.2 | ✅ | ✅ | ✅ | ✅ |
| A reminder that reaches a device after its time (the phone synced late, the computer was asleep) still pops up once, marked "Missed", if it's at most a day old | 0.7 | ✅ | ✅ | ✅ | ✅ |
| Settings → Sync shows when the phone last synced in the background, and **Allow Background Sync** stops Android holding it back to save battery | 0.7 | — | — | — | ✅ |
| Live countdowns: pick a day **and a time** like a reminder; the pill ticks every second (**⏳ Fri 25 Dec, 18:00 · 16d 4h 23m 10s**) | 0.7 | ✅ | ✅ | ✅ | ✅ |
| Repeating reminders (daily, weekdays, weekly, monthly, yearly; a repeating to-do moves to its next time when ticked) | 0.7 | ✅ | ✅ | ✅ | ✅ |
| Snooze a reminder from its notification (10 min, 1 hour, tomorrow) | 0.7 | ✅ while the notification is on screen | ✅ under Options | ✅ (if the desktop shows buttons) | ✅ |
| Countdowns notify when they reach zero (can be turned off) | 0.7 | ✅ | ✅ | ✅ | ✅ |
| "Days since" counters (`/since`, `⏱ 2026-01-01` shows "since 1 Jan · 342 days") | 0.7 | ✅ | ✅ | ✅ | ✅ |
| Smart dates: dates you write ("25 Dec 5pm", "next Friday", "25/12/2026") get a dotted underline; click one to make it a reminder, countdown or "days since" | 0.7.1 | ✅ | ✅ | ✅ | ✅ |
| Calendar: a month with the reminders, countdowns and daily notes of each day | 0.7.1 | ✅ | ✅ | ✅ | ✅ |
| To-dos: every note's unticked checklist items in one list (Overdue, Today, Upcoming, No Date); tick them there | 0.7.2 | ✅ | ✅ | ✅ | ✅ |
| Board view: a note's `## headings` as columns and its list items as cards; drag cards (phones: tap → Move to) | 0.7.2 | ✅ | ✅ | ✅ | ✅ |
| Focus mode: only the note's text (F11 or ••• → Focus Mode) | 0.7.3 | ✅ F11 | ✅ F11 | ✅ F11 | ✅ ••• menu |
| Quick switcher: Ctrl+K (⌘K) and type part of a title to open a note | 0.7.3 | ✅ | ✅ | ✅ | ✅ ••• → All Commands → Go to Note |
| Saved searches in the sidebar (the ☆ in the search box) | 0.7.3 | ✅ | ✅ | ✅ | ✅ |
| Archive: ••• → Archive moves a note to an Archive folder kept out of All Notes | 0.7.3 | ✅ | ✅ | ✅ | ✅ |
| Note icons: ••• → Icon… puts an emoji at the start of the title | 0.7.3 | ✅ | ✅ | ✅ | ✅ |
| Countdown widget (the next countdown, or one you choose; a ticking clock in the last day) | 0.7.4 | — | — | — | ✅ |
| Today widget: the date, your next reminders, Today's note and + | 0.7.4 | — | — | — | ✅ |
| Unlock locked notes with your fingerprint (Android 9 and newer) | 0.7.4 | — | — | — | ✅ |
| Automatic daily backup: a .zip of every note in a folder you choose, the newest 10 kept | 0.7.5 | ✅ while Notter runs | ✅ while Notter runs | ✅ while Notter runs | ✅ when you open Notter |

---

## Installing

Notter isn't signed with a paid developer certificate, so each system shows a warning
the first time. That's expected; here's how to get past it safely.

Download the file for your system from the **Releases** page of this repository.

### Windows
1. Download `Notter_x.y.z_x64-setup.exe` (or the `.msi`).
2. Double-click it. If Windows shows **"Windows protected your PC"**, click **More info** → **Run anyway**.
3. Notter installs for your user account and appears in the Start menu.

### macOS (Apple Silicon and Intel)
1. Download `Notter_x.y.z_universal.dmg`, open it, and drag **Notter** into **Applications**.
2. Open Notter. macOS says *"Notter.app" Not Opened* (Apple can't check apps that aren't paid-signed).
   Click **Done** (not "Move to Trash").
3. Open **System Settings → Privacy & Security**, scroll down to **Security**, and next to
   *"Notter.app" was blocked* click **Open Anyway**. Confirm with your password or Touch ID.
4. Open Notter again and click **Open Anyway**. This is needed only once; updates don't ask again.
5. No **Open Anyway** button, or macOS says the app **"is damaged"**? Open the **Terminal** app,
   paste this line and press Enter, then open Notter again:
   ```
   xattr -dr com.apple.quarantine /Applications/Notter.app
   ```

### Linux
- **AppImage** (any distribution): download `Notter_x.y.z_amd64.AppImage`, right-click → Properties →
  allow executing as a program (or run `chmod +x Notter_*.AppImage`), then double-click it.
  On Ubuntu 24.04+ you may first need `sudo apt install libfuse2t64`.
- **Debian/Ubuntu package**: `sudo apt install ./Notter_x.y.z_amd64.deb`

### Android
1. On your phone, open the Releases page and download `Notter_x.y.z_android.apk`.
2. Tap the downloaded file. Android asks to allow installing apps from your browser (or Files app):
   tap **Settings**, turn on **Allow from this source**, go back and tap **Install**.
3. If Google Play Protect warns about an unknown app, tap **More details → Install anyway**.

### Updates
- **Windows, macOS, Linux AppImage**: a few seconds after Notter starts it checks for a new version and
  offers it at the bottom of the window: **Update Now** installs it and restarts Notter, **Later** doesn't
  ask again for that version. You can also use **Settings → About → Check for Updates**.
- **Android**: Notter offers a new version at the top of the screen; **Download** opens the Releases page.
  Download the new `.apk` and install it over the old one. Your notes stay.
- **Linux .deb**: download the new file from Releases and install it over the old one. Your notes stay.

---

## Using Notter

| Action | Windows / Linux | Mac |
|---|---|---|
| **All commands and shortcuts** | **Ctrl+/** | **⌘/** |
| New note | Ctrl+N | ⌘N |
| Today's note | Ctrl+D | ⌘D |
| New folder | Ctrl+Shift+N | ⌘⇧N |
| Find in this note | Ctrl+F | ⌘F |
| Find and replace in this note | Ctrl+H | ⌘⌥F |
| Search all notes (from any folder) | Ctrl+Shift+F | ⌘⇧F |
| Back / Forward (last notes you opened) | Alt+← / Alt+→, or the mouse's back/forward buttons | ⌘[ / ⌘] |
| Show or hide the outline | Ctrl+Shift+O | ⌘⇧O |
| Insert anything (date, table, checklist, your snippets) | type `/` in a note | type `/` in a note |
| Insert an emoji | type `:` and a name, e.g. `:pin` | type `:` and a name, e.g. `:pin` |
| Select paragraph → note → everything | Ctrl+A (press again to grow) | ⌘A |
| Copy as Markdown (the selection, or the whole note) | Ctrl+Shift+C | ⌘⇧C |
| Move the line (or list item, table row, heading with its section) up / down | Alt+↑ / Alt+↓ | ⌥↑ / ⌥↓ |
| Add a cursor (type in several places at once) | Alt+click, or Ctrl+Alt+↑ / ↓ | ⌥-click, or ⌥⌘↑ / ↓ |
| Also select the next copy of the selected word (press again for more) | Ctrl+Shift+D | ⌘⇧D |
| Back to one cursor | Esc | Esc |
| Close the note (a note in its own window closes) | Esc Esc (twice, quickly) | Esc Esc |
| Checklist | Ctrl+Shift+L | ⌘⇧L |
| Bold / Italic / Underline / Strikethrough | Ctrl+B / I / U / Shift+S | ⌘B / I / U / ⇧S |
| Highlight (yellow) | Ctrl+Shift+H | ⌘⇧H |
| Undo / Redo | Ctrl+Z / Ctrl+Y | ⌘Z / ⌘⇧Z |
| Settings | Ctrl+, | ⌘, |
| Delete selected note (from the list) | Delete | ⌘⌫ |
| Quick Note from anywhere (even when Notter is in the background) | Ctrl+Alt+N | ⌥⌘N |
| Select several notes | Ctrl+click / Shift+click | ⌘-click / ⇧-click |
| Make everything bigger / smaller | Ctrl + / Ctrl − (Ctrl+0 resets) | ⌘+ / ⌘− |

- **The first line is the title.** It's shown large and bold, and the note's file is named after it.
- **Folders:** click the folder icon next to "Folders". Right-click a folder to rename, move, colour or delete it
  (on a phone: press and hold it). **Move to…** puts it inside another folder or back at the top level. On a
  computer you can also drag notes onto folders to move them, or drag a folder onto another folder. Folder
  colours are saved with your notes (in a hidden `.notter` folder inside the notes folder), so they sync to your
  other devices.
- **Hide a folder from All Notes:** right-click it (phone: press and hold) → **Hide from All Notes**. Its notes,
  and its subfolders' notes, stay in the folder and in search, but All Notes (and the phone widgets' Pinned and
  Recent lists) leave them out; the number next to "All Notes" shows how many are hidden. **Show in All Notes**
  undoes it. Like colours, this syncs to your other devices.
- **The formatting bar** is simple by default: point at the list button for bulleted, dashed and numbered lists
  (a click makes a checklist), and at **+** for a table, link, picture, file (PDF, …) or sketch. On a phone, tap
  them. Settings → Editor → **Formatting bar** → **Every button** shows every button instead.
- **Pin, duplicate, move or share** a note from its ••• menu or by right-clicking it; pinned notes stay on top.
  **Share** copies the note (as text or Markdown), saves it as a file (.md, .txt, web page), prints it or saves
  it as a PDF; on Android it opens the share sheet. **Print or Save as PDF…** works on Android too (since 0.6.1):
  ••• → **Share…** → **Print or Save as PDF…**, or press and hold a folder → **Print Folder or Save as PDF…**.
  Android's print dialog offers your printers and **Save as PDF**.
- **Copy as Markdown:** select some text and press **Ctrl+Shift+C** (Mac: ⌘⇧C), or choose **Copy Selection as
  Markdown** in the ••• menu, to copy it with its Markdown: `**bold**`, `[links](…)`, `- [ ]` checklists, `##`
  headings, tables. Part of a line copies just that text (with its formatting); a whole line or several lines
  keep their heading and list markers. With nothing selected it copies the whole note exactly as it is in its
  file (without the hidden header with its id and dates).
- **Sort** the list with the button next to the folder name: by date edited, date created or title.
- **Where is this note?** The folder path is shown above the open note (click a part to open that folder), and
  search results show each note's folder. Both can be changed in Settings → General.
- **Slash commands:** type `/` in a note for a menu: `/today`, `/date` (calendar), `/time`, `/datetime`,
  `/checklist`, `/table`, `/note` (link to a note), `/code`, `/quote`, `/divider`, `/sketch`, `/formula`, `/diagram`, headings and more. Make your own in **Settings → Snippets**
  (for example `/sig` for your signature). Date and time formats are in Settings → Editor.
- **Emoji:** type `:` and a few letters of what you want, like `:pin`, `:beach` or `:blue square`, and pick from the
  list (↑ ↓ and Enter, or click/tap). Typing more narrows it; Esc closes it. The ones you used lately come first.
  `/emoji` opens the list too. The emoji goes into the note as an ordinary character. The `:` has to start a line or
  follow a space or bracket, so times like `10:30` and web addresses are left alone.
- **Tables:** click the table button (or type `/table`) for a new table. With the cursor in a table, the same
  button opens a menu to add or delete rows and columns (on a computer, right-click a cell for it too), or type
  `/row`, `/column`, `/deleterow`, `/deletecolumn` in a cell. Tab moves to the next cell (and adds a row at the
  end). Wide tables scroll sideways. There's no limit on columns.
- **Sort a table:** put the cursor in the column to sort by, then use the table button (or right-click a cell) →
  **Sort Column A→Z** or **Sort Column Z→A**, or type `/sortaz` or `/sortza` in a cell. The header row stays on top.
  Numbers sort by value (9 before 10), capitals and accents don't matter, and empty cells go last. Rows that are
  equal keep their order: to sort by Category and, inside each category, by Place, sort by Place first and then by
  Category. Ctrl+Z (Mac: ⌘Z) puts the old order back.
- **Tidy a checklist:** with the cursor anywhere in a checklist, open the note's ••• menu for **Move Checked Items to
  Bottom**, **Uncheck All**, **Check All** and **Delete Checked Items** (or type `/movechecked`, `/uncheckall`,
  `/checkall` or `/deletechecked` on an item). They work on the whole checklist, indented sub-items included. A
  sub-item always stays under its item: it moves with it, and is deleted with it. Moving keeps the order within the
  unchecked items and within the checked ones, at every level. Uncheck All is handy for a packing list you use
  again; a reminder (⏰) on a line that is unticked again comes back on. Ctrl+Z (Mac: ⌘Z) undoes any of them.
- **Outline:** the list icon at the top of a note shows its headings on the left or right (Settings → Editor).
- **Fold a section:** point at a Title, Heading or Subheading and click the small arrow to its left (on a phone the
  arrow is always there: tap it). Everything up to the next heading of the same size folds away; click again to
  open it. `/foldall` and `/unfoldall` do the whole note. Folding only hides: the text is still saved and found by
  search, and Notter remembers what you folded in each note on this device.
- **Move lines:** put the cursor in a line and press **Alt+↑** or **Alt+↓** (Mac: ⌥↑ / ⌥↓) to move it up or down; select
  several lines to move them together. A list item takes the items under it along and stays in its own list; in a
  table the row moves (the header row stays at the top); in a callout box or a column, lines stay inside it. A heading
  takes its whole section along (everything up to the next heading of the same or a bigger size) and swaps places
  with the section above or below; a folded heading moves with what it hides and stays folded. Undo puts a move back.
- **Columns:** type `/columns` (or `/columns3` for three) to put boxes side by side; write anything in them (lists,
  checklists, tables, pictures). Click the small columns button to their right to add a third column or remove the
  columns (the text stays, one column after the other); or type `/removecolumns`. On a phone, or when the note is
  narrow, the columns show one under the other. Other apps show them one after the other too.
- **Callout boxes:** `/callout` (a blue Note box), `/tip`, `/important`, `/warning` or `/caution`. Click the box's
  label to change its type, turn it back into a quote or remove the box; type an optional title next to the label.
  Typing `> [!tip] ` also makes one. They're saved like GitHub and Obsidian write them, so they show up there too.
- **Highlight and colour:** select text and press **Ctrl+Shift+H** (Mac: ⌘⇧H) for a yellow highlight, or click the
  marker button in the toolbar for other highlight colours, text colours and **None**. Typing `==word==` highlights
  too. Highlights are saved as `==text==`, like Obsidian and Typora.
- **Recently Deleted** keeps deleted notes for 30 days. Open one to restore it.
- **On a phone:** swipe a note right to pin it, left to delete it. The back gesture goes back. **Undo** and
  **Redo** are at the right end of the formatting bar. To move, pin or delete several notes, press and hold one →
  **Select**, tap the others (or **Select All**), then pick **Move**, **Pin** or **Delete** at the bottom. A note's
  **••• → All Commands** lists everything Notter can do (also Forward and moving lines up or down).
- **Math:** `rent = 1450`, `food = 600`, then `rent + food =` shows `2050`. Also units
  (`5 km to miles =`), percentages (`15% of 80 =`, `80 + 15% =`), functions (`sqrt(2) =`),
  and currencies (`100 USD to EUR =`, using daily rates that keep working offline). Press **Tab**
  (or click/tap the grey answer) to write a result into the note. Turn math off in Settings, or for one note in its ••• menu.

### Links, tags and search
- **Link notes:** type `[[` (or `/note`) and pick a note (or type a new title). Ctrl/⌘+click a link to open it. Under each note,
  **Linked from** lists the notes that link to it. Renaming a note updates the links to it.
- **Web links:** paste a web address and it becomes a link; a moment later the link shows the page's name instead of
  the address (Ctrl+Z, Mac: ⌘Z, brings the address back). Google Maps links show the place, like **📍 Oludeniz Beach**.
  To link some text instead, select it first, then paste. Turn this off in Settings → Editor.
- **Tags:** write `#idea`, `#work/meetings` anywhere in a note. Tags appear in the sidebar; click one to see its notes.
- **Search filters:** `in:Work`, `#idea`, `is:pinned`, `is:locked`, `has:todo`, `has:image`, `has:attachment`, `has:reminder`,
  `edited:week`, `created:2026-11`, and `-` to exclude (`-in:Archive`). Click the search box to see them all
  (the ↓ and ↑ keys move through them, Enter picks one).
- **Where search looks:** the search box searches the folder (or tag) that's open; "Search All Notes" under it,
  or Ctrl+Shift+F (Mac: ⌘⇧F), searches everything.
- **Find and replace in a note:** press **Ctrl+H** (Mac: ⌘⌥F), or open Find (Ctrl+F, or ••• → Find in Note) and click
  the small arrow at its left. Type what to find and what to put instead, then click **Replace** (changes the
  highlighted one and goes to the next; Enter in the "Replace with" box does the same) or **Replace All** (it shows how
  many it changed; one Undo puts them all back). Capitals and accents don't matter ("cafe" also finds "Café"), and the
  new text keeps the bold, link or colour of the old. Formulas and diagrams are left alone.
- **Several cursors:** hold **Alt** (Mac: ⌥) and click to put another cursor there (hold Alt and drag to select
  another piece of text), or press **Ctrl+Alt+↓ / ↑** (Mac: ⌥⌘↓ / ↑; on Windows and Linux Shift+Alt+↓ / ↑ works too) to add one on the
  line below / above. To change a word everywhere, double-click it and press **Ctrl+Shift+D** (Mac: ⌘⇧D) to also
  select the next place with the same word (each press adds one more), or click **Select All** in Find and Replace
  (or press Alt+Enter in the find box) to select every match. Then whatever you type, delete or paste happens at every
  cursor, and Bold, Italic and colours work on every selection. Copying copies every selected piece, one per line;
  pasting as many lines as there are cursors puts one line at each. Press **Esc**, or click anywhere, to go back to one
  cursor. Ctrl+Z (Mac: ⌘Z) undoes the typing at all cursors at once.
- **Smart search (optional):** Settings → AI → Smart search → Turn On (a one-time 31 MB download). Searches then also
  show notes with **related words** ("teeth" finds "Dentist", "doctor appointment" finds "Dentist: teeth cleaning on
  Tuesday", "fitness" finds "Workout"). It knows words, not ideas: "trip" won't find a note that only mentions flights and
  a hotel. In a folder or tag, it looks only there. Runs offline on your device.

### Today's note, templates and backups
- **Today's note:** press **Ctrl+D** (Mac: ⌘D) or the calendar button at the top of the sidebar. It opens today's note,
  or makes it in the **Daily** folder, titled like "Sunday, 29 November 2026". The folder, the title and a template
  for daily notes are in **Settings → General**.
- **Templates:** every note in the **Templates** folder is a template. Click the small arrow next to the new-note button
  (or right-click the button; on a phone, press and hold the round + button) and pick one. In a template, `{date}`,
  `{time}`, `{datetime}` and `{title}` are filled in, and `{cursor}` is where typing starts. Templates are ordinary notes
  (they sync, and search finds them with a small "Template" label). Right-click a folder → **Template for New Notes…**
  to have New Note in that folder always start from a template.
- **Back up:** **Settings → General → Back Up All Notes…** (or Ctrl+/) saves one .zip with every note, folder and
  attachment, named like `Notter backup 2026-11-29.zip` (on Android it opens the share sheet). For one folder,
  right-click it → **Export Folder as Zip…** (it takes along the pictures and files its notes use).
- **Back up every day:** **Settings → General → Backup → Back up every day**, then **Choose Folder…** (pick one
  outside the notes folder, e.g. one your cloud drive copies). Once a day Notter saves `Notter daily backup YYYY-MM-DD.zip`
  there and deletes the oldest of those beyond 10 (only its own daily backups: backups made with Back Up All Notes and
  other files in the folder are left alone). On a
  computer it happens while Notter runs (also in the tray); on a phone when you open Notter. **Back Up Now** makes
  one right away; Settings shows when the last one was made, or what went wrong.
- **Print a folder:** right-click a folder → **Print Folder or Save as PDF…**: every note in it (and its subfolders)
  on its own page.
- **Word count:** ••• → **Word Count** shows words, characters, paragraphs and reading time for the note, and for the
  selected text when there is some. Chinese and Japanese characters count as one word each.
### Reminders, countdowns and "days since"
- **Set a reminder:** type `/remind` in a note, pick the day and the time (click a time, use − / +, or type it, e.g.
  `1730`), then **Set**. The note gets a line like `⏰ 2026-12-01 09:00`, shown as a chip **⏰ Tue 1 Dec, 9:00**
  (red once it's overdue). You can also type that text yourself (24-hour time; without a time it's 9:00).
  Click (or tap) the chip to change the time or **Remove** it.
- **To-dos:** put the reminder on a checklist item (`- [ ] Call the dentist ⏰ 2026-12-01 09:00`); ticking the box
  turns the reminder off.
- **Repeating reminders:** in the picker, choose **Repeat**: Daily, Weekdays (Monday to Friday), Weekly, Monthly or
  Yearly. The note gets `⏰ 2026-12-01 08:00 🔁 every day` (you can also type `every 2 weeks`, `every 3 months` …),
  shown as **⏰ Wed 2 Dec, 8:00 🔁 daily**.
  - On a plain line it goes off every time, and the chip shows the next time.
  - On a checklist item it's a to-do: it goes off at the time written (red once overdue), and ticking the box moves
    it to the next time and unticks it (Ctrl+Z undoes both). "Every month" on the 31st goes off on the last day of
    shorter months.
- **Snooze:** a notification's **10 min**, **1 hour** and **Tomorrow** (9:00) buttons hide it and show it again
  then, on that device only (the note doesn't change). On Windows the buttons work while the notification is on
  screen, not from the notification centre; on a Mac they're under **Options**.
- **Notifications:** the note's title and the reminder's line pop up at that time.
  - Windows, Mac, Linux: while Notter is running, also when it's only in the tray / menu bar (closing the window
    keeps it running; turn on **Open Notter when you sign in** in Settings → General so it's always there).
    Reminders that went off while Notter was closed pop up when it starts, marked "Missed" (up to a day late).
    Click the notification to open the note. Mac: if none appear, allow Notter in System Settings → Notifications.
  - Android: the phone shows them on time, also when Notter is closed or the phone is asleep, and again after a
    restart. The first time you set a reminder, Android asks to allow notifications. Tap one to open its note.
    If your phone hides notification contents on the lock screen (Android Settings → Notifications), a locked
    phone shows only **Reminder** and the time, not the note's title or text.
  - Each device notifies on its own (a reminder synced to your phone and your PC pops up on both). Turn them off in
    Settings → General → Reminders. Locked notes never notify (their text is encrypted).
  - A reminder added on another device reaches this one with its next sync. If that's after the reminder's time
    (the phone syncs about every 30 minutes while Notter is closed), it pops up as soon as it arrives, marked
    "Missed", if it's at most a day old. A reminder written with a time that has already passed never pops up.
- **Reminders list:** **Reminders** in the sidebar lists the notes with reminders, soonest first (overdue ones at
  the top); the number is how many are still to come. Search with `has:reminder`.
- **Countdowns:** type `/countdown`, pick the day and the time (like a reminder), then **Set**. The note gets
  `⏳ 2026-12-25 18:00`, shown as **⏳ Fri 25 Dec, 18:00 · 16d 4h 23m 10s**, counting down every second (bold in
  the last day). At zero it says "now", then "12 min ago", "3 days ago". Click the pill to change or remove it.
  When it reaches zero a notification pops up (like a reminder; turn that off in Settings → General → Reminders →
  **Notify when a countdown reaches zero**). `⏳ 2026-12-25` without a time counts to the start of that day and
  notifies at 9:00 that day. Devices still on Notter 0.6.2 or older show the pill counting days, with the time as
  plain text after it.
- **Days since:** type `/since` and pick a day: `⏱ 2026-01-01` shows as **⏱ since 1 Jan · 342 days** (e.g.
  `No sugar ⏱ 2026-11-01`). It updates at midnight and never notifies.
- **Smart dates:** dates you write yourself get a faint dotted underline: "25 Dec", "Fri 25 Dec 5pm", "December
  25, 2026", "25/12/2026", "2026-12-25", "tomorrow at 9:30", "next Friday", "in 3 days" (English month and day
  names). Click (or tap) one for **Remind Me…**, **Count Down…** or **Days Since…**: the picker opens at that date,
  and **Set** turns the words into the pill. Whether 03/04 is 3 April or March 4 follows your date format in
  Settings → Editor. A date without a year is this year's (next year's if this year's was over a week ago). Not in
  code, links or the note's title. Turn it off in Settings → Editor → **Smart dates**.
- **To-dos:** **To-dos** in the sidebar lists the checklist items you haven't ticked, from every note (not
  templates or folders hidden from All Notes): **Overdue**, **Today** and **Upcoming** by the reminder on the line,
  then **No Date**. The number next to it counts the ones due today or overdue. Tick one there and it's ticked in its
  note (a repeating one moves to its next time); click its text to open the note.
- **Board view:** ••• → **Show as Board** shows the note's `## headings` as columns and the list items under them as
  cards (it stays an ordinary note: **Show as Note** goes back). Drag a card to another column with the mouse; on a
  phone, tap it for **Move to…**. Tick cards, **+ Add** a card, **+ Column** for a new heading. A note without
  headings gets **Make a Board**: To do, Doing and Done, with its checklist sorted into them. Each change is one
  undo step. Which notes show as boards is remembered on each device.
- **Focus mode:** **F11** (or ••• → **Focus Mode**) hides everything but the note's text: the folders, the note list,
  the bars and the outline. **Leave Focus** (top right, shows when you point at it) or F11 brings them back.
- **Quick switcher:** **Ctrl+K** (Mac: ⌘K) lists your recently edited notes; type part of a title and press Enter
  to open it. (Ctrl+P prints.)
- **Saved searches:** type a search (e.g. `#work has:todo`) and click the ☆ in the search box: it's kept under
  **Saved Searches** in the sidebar. Click it to search again; click the filled ☆, or right-click it in the sidebar,
  to remove it. Saved on this device.
- **Archive:** ••• → **Archive** moves the note to an **Archive** folder (made the first time) that's hidden from All
  Notes and the To-dos; open the folder to see archived notes. **Move Out of Archive** takes one back.
- **Note icons:** ••• → **Icon…** and pick an emoji (type to search): it goes at the start of the note's title, so it
  shows in the note list, syncs, and other apps see it too. **Remove Icon** in the same window. Links to the note
  follow, like for any new title.
- **Calendar:** **Calendar** in the sidebar shows a month. A dot under a day means reminders (orange), a countdown
  ending (purple) or a daily note (circle); repeating reminders show on every day they go off. Click a day for its
  list, and an entry to open its note. **Today** goes back to this month; on today, **Today's Note** opens or makes
  it.

### Version history
Every note keeps earlier versions: ••• → **Version History…** shows them with a preview; **Restore** puts one back
(and keeps today's text too). Versions are saved about every 10 minutes of editing and before sync, AI edits,
restores and deletes, and kept for up to 90 days (at most 50 MB of versions per note: for a very big note the
oldest go first). Notes deleted permanently can be recovered from
**Recently Deleted → Recover notes deleted permanently…**

### Quick capture
- **Desktop:** press **Ctrl+Alt+N** (Mac: ⌥⌘N) anywhere to jot a note in a small window; Ctrl+Enter saves it. Change the
  shortcut and the folder for quick notes in Settings → General.
- **Android:** in any app, **Share → Notter** saves the shared text or link as a new note.

On a computer, closing the Notter window doesn't quit it: Notter stays in the system tray (the menu bar on a Mac), so
the shortcut keeps working. Open the window again from the tray icon (Mac: also the Dock); quit from the icon's menu
(Mac: also ⌘Q).
You can turn this off in Settings → General, and turn on **Open Notter when you sign in** to have it start quietly in
the tray. (On Linux the tray needs `libayatana-appindicator3`, which most desktops have.)

### More
- **Resize pictures:** point at a picture (or click or tap it) and drag the small dot at its bottom-right or
  bottom-left corner. It keeps its shape, and can't get smaller than a fingertip or wider than the text. Undo puts
  the old size back; double-click (or double-tap) the dot for the picture's own size. Sketches resize the same way.
  The size is saved in the note the way Obsidian writes it, `![Cat|300](…)` (300 pixels wide); other apps still
  show the picture.
- **Attach files:** drop any file (PDF, document…) into a note, or ••• → Attach File. It shows as a small chip:
  click (or tap) it to open the file in its usual app; Backspace removes it. For your safety Notter only opens
  documents, pictures, audio, video and .zip files this way: a program, script or shortcut (`.exe`, `.bat`, `.lnk`…)
  is shown in its folder instead, so a link that says "Invoice.pdf" can never start a program.
- **CSV files (spreadsheets):** drop a CSV file into a note, attach it, or type `/csv` (or Ctrl/⌘+/ → Import
  CSV…). A file that fits (up to 500 rows, 50 columns and 10,000 cells) becomes an editable table in the note
  (columns with nothing in them are left out of a very wide file); a bigger one is attached instead. Click (or tap) an attached CSV to see it in a fast viewer: click a column
  name to sort, type to filter, and Insert as Table to put the rows you see into the note. Search also finds
  what's inside attached CSV and TSV files (the first 2 MB of each), showing the matching row; locked notes are
  left out.
- **Several notes at once:** Ctrl/⌘-click or Shift-click notes in the list, then move, pin or delete them together.
- **Home-screen widgets (Android):** touch and hold an empty spot on the home screen → **Widgets** → **Notter**.
  - **Notes list:** pick what it shows when you add it: **Pinned**, **Recent** or one folder. Tap a note to
    open it, **+** for a new note (in that folder), or the list's name to show something else. It can be made
    bigger or smaller. Locked notes show only their title.
  - **Quick buttons:** **New note**, **Today** (today's note), **Last note** (the one you edited last) and
    **Search**.
  - **Countdown:** the time left until the next countdown in your notes (`⏳`), or one you pick when you add it (touch
    and hold it → reconfigure to change). Days, then in the last day a clock that ticks by itself; "Today" or "Now"
    when it's reached. Tap it to open the note.
  - **Today:** the date, your next four reminders (tap one to open its note), **Today's note** and **+**.

  The widgets update a moment after you change a note, and keep working while Notter is closed.
- **A note in its own window:** double-click a note in the list, or right-click it (or its ••• menu) → **Open in
  New Window**. **Open Side by Side** puts the main window on the left half of the screen and the note on the right,
  so you can read one note while writing another. Each note gets one window; opening it again brings that window to
  the front. Changes in one window show in the others as soon as they're saved. Closing Notter closes them too.
- **Favourite folders:** right-click a folder → Add to Favourites.
- **Text size, font and line width:** Settings → Editor, with a preview of the font. Fonts: System, **Inter**,
  **Easy to Read** (Atkinson Hyperlegible, made for low vision), **Rounded**, Serif, **Lora**, **Handwriting** (Caveat)
  and Monospaced. The bold ones are built into Notter, so a note looks the same on your computer and phone.

### Sketches, formulas and diagrams
- **Sketches:** type `/sketch` (or ••• → Add Sketch…) to draw with the mouse, a pen or your finger: pen, marker,
  eraser, six colours, three sizes, undo and redo. A pen's pressure makes lines thicker or thinner. **Done** puts the
  sketch in the note as an ordinary picture (an SVG file in `_attachments`, so other apps show it too). To change it,
  click the sketch and choose **Edit Sketch** (or double-click it). Sketches are on white paper in light and dark mode.
- **Formulas (optional add-on, 0.6 MB):** write LaTeX between dollar signs, `$\frac{1}{2}$` in a line, or type `/formula`
  (or `$$` and Enter on an empty line) for a formula on its own lines. Turn it on in **Settings → Add-ons → Formulas**;
  formulas then show as real math, and as text again while the cursor is in them. Money stays money: `$5 and $10`
  is never a formula. Without the add-on the text simply stays as you typed it.
- **Diagrams (optional add-on, 3.6 MB):** type `/diagram` for a small flowchart to change, or write any
  [Mermaid](https://mermaid.js.org) code in a code block with the language `mermaid`. Turn it on in
  **Settings → Add-ons → Diagrams**; the picture then shows instead of the code (click it to edit; while you edit, it
  updates under the code). Mistakes are explained under the code. Diagrams follow light and dark mode.
- Both add-ons are downloaded only when you turn them on (from fixed versions, checked against fingerprints built into
  Notter), and work offline afterwards. Your notes always keep the plain text, so they stay readable anywhere.

### Locked notes
Lock a note from its ••• menu. The first time, you create a password (at least 8 characters, with an optional hint).
Locked notes are encrypted in the file, in sync and in exports; the list, search, other programs and AI apps only see
a short title (at most 40 characters, or just "Locked note" for a note of one line). One password opens all locked
notes; they lock again after 15 minutes or when you close the window (or with the open-padlock button).
**A forgotten password can't be recovered.**

- **Fingerprint (Android 9 and newer):** **Settings → Locked notes → Unlock with fingerprint**, type the password once.
  Then a locked note asks for your fingerprint (**Use Fingerprint** tries again; **Use password** to type it). The
  password stays on the phone, encrypted with a key that only a fingerprint check can use; adding a new fingerprint
  turns this off (turn it on again with the password).

- **Pictures and files** in a locked note are encrypted too (since 0.6): in the `_attachments` folder they show up as
  `….locked` files that no other program can open. Notter shows them only in memory; a PDF or other file you open
  is unlocked into a private temporary folder that is emptied when locked notes lock again. Removing the lock turns
  them back into normal files. Notes locked with 0.4 or 0.5 get this the next time you open them.
  If a picture had already synced to your other devices before you locked its note, they keep their normal copy
  until you open the locked note there once (Notter then removes it). For private pictures, lock the note first,
  then add them.
- **Changing the password** on one device: on other devices the old password still opens the notes it locked,
  and Notter says that some notes use a different password. To switch that device over, choose **Lock Now** in
  Settings → Locked Notes and unlock with the new password. Older versions in a note's
  history keep the password they were saved with (Notter asks for it if you open one).
- **Older Notter versions** (0.5 and before) can't open notes locked or edited with 0.6 (they ask you to update);
  nothing is lost. Update every device that should open locked notes.
- If a locked note's lock is removed on another device while you're typing in it, your text is saved as a new locked
  note instead (never as plain text). A sync conflict with a locked note never leaves a readable copy on other devices.
- **On Android** locked notes also lock once Notter has been in the background for a minute (Home, another app, or
  the screen turned off; a quick trip to pick a photo or share something keeps them open), and while a locked note
  is open the screen can't be captured and the recent-apps screen shows it blank.

### AI connection (optional add-on)
**Settings → AI → Install** downloads a small add-on (about 3 MB, checked against the app's signing key and made
for this version of Notter), then
**Connect to Claude** sets up the Claude desktop app. For Claude Code, copy the command shown there into a
terminal. Claude can then search and read your notes (and, if you allow it, create and edit them, never delete).

Since 0.6.2 Claude knows how Notter writes everything in the **/** menu (callouts, columns, colours, note links,
formulas, diagrams, your date format and your snippets), and it has tools to **set reminders and countdowns**
(they appear as date pills and the reminders notify you), list your reminders, and move and pin notes. Ask it, for
example, "remind me tomorrow at noon to review the CPO note" or "turn the date in that line into a real reminder".
After updating Notter, open **Settings → AI** and click **Update** so Claude gets the new add-on (quit Claude first
on Windows).

### Where your notes are
- **Desktop:** the folder you chose on first start (default: `Documents/Notter`).
  Use **Settings → Show Notes Folder** to open it. You can change it anytime (**Settings → General → Change…**).
  If you go back to a folder you already used since Notter started, its pictures show again after you restart
  Notter. A note in its own window opens Settings in the main window.
- **Android:** inside Notter, where only Notter can see them. Use **Settings → General → Back Up All Notes…**
  to save or share a copy. To open and edit them with other apps too (file managers, Markor, Obsidian), use
  **Settings → General → Notes folder → Move to a Visible Folder…** (Android 11 or newer): Notter asks for
  "All files access" and moves them to `Documents/Notter`. Locked notes stay encrypted there. Any app can add
  files to that folder (Notter treats them like your notes), and a `.nomedia` file keeps the notes' pictures out
  of Gallery. Notes in the visible folder aren't in the phone's own backup, so use sync or **Back Up All
  Notes**. **Move Back Inside Notter…** brings them back. A `Documents/Notter` that already has files in it
  isn't used. If you turn "All files access" off later, Notter tells you when it opens and offers to allow it
  again or to move the notes back inside. The phone's own backup (Google backup, copying to a new phone) takes
  along only the notes (locked ones stay encrypted), and Google backup only when it's end-to-end encrypted (the
  phone has a screen lock). Settings, sync passwords, the locked-notes password check and version history stay on the old
  phone: after a restore, set up sync again, and enter the locked-notes password once (the hint isn't kept).

Each note looks like this on disk. Only the few lines at the top are added by the app:

```markdown
---
id: 01JDX3Z5V6K8M9N0P1Q2R3S4T5
created: 2026-11-28T09:30:12Z
updated: 2026-11-28T09:31:00Z
pinned: false
---
# Shopping

- [ ] Milk
- [x] Coffee
```

- Images go in `_attachments` and are linked with normal relative Markdown links. A resized picture has its
  width after a `|` in its description: `![Cat|300](../_attachments/cat.png)`.
- Deleted notes are moved to the hidden `.trash` folder.
- If another program (a text editor, an AI tool) changes or adds files, Notter notices within a second.
- Notter never follows shortcuts (symbolic links, junctions) inside the notes folder, and leaves notes bigger than
  10 MB alone: it doesn't show, change or sync them.
- The search index and settings are kept separately in the app's own data folder and are rebuilt automatically.

---

## Setting up sync (free)

Sync keeps notes identical on all your devices. It uses storage **you** own; there's no
Notter server. In the storage, your notes are plain `.md` files you can download any time
(unless you turn on encryption).

### Option 1: Cloudflare R2 (recommended, free up to 10 GB)
1. Go to **dash.cloudflare.com** and create a free account.
2. In the left menu open **R2 Object Storage**. The first time, Cloudflare asks you to activate R2
   and add a payment method. The free plan covers far more than notes need, so you won't be charged.
3. Click **Create bucket**, name it (e.g. `my-notes`), keep the defaults, and click **Create bucket**.
4. Back on **R2 Object Storage**, click **Manage API tokens** → **Create API token**.
   Choose **Object Read & Write**, limit it to your notes bucket, then click **Create**.
5. Copy the **Access Key ID**, the **Secret Access Key** (shown only once) and the
   **endpoint** (`https://<account-id>.r2.cloudflarestorage.com`).
6. In Notter: **Settings → Sync → Cloudflare R2 / S3**. Paste the endpoint, bucket name, and both keys,
   click **Test Connection**, then **Save & Sync**.
7. Repeat step 6 on every device with the same details.

### Option 2: WebDAV
Any WebDAV server works (Nextcloud, ownCloud, Synology, many NAS boxes). Enter the folder URL,
username and password in **Settings → Sync → WebDAV**. Use an `https://` address; a plain `http://` one only
works for a server on your own network (like `http://192.168.1.10`), because it would send your password and
notes unprotected over the internet.

### How sync behaves
- Syncs when the app opens, a few seconds after you stop typing, every minute while open, and when
  the app goes to the background or closes. The small status at the bottom of the sidebar shows
  *Synced*, *Syncing…*, *Offline* or *Sync error* (click it for details).
- **Android, while Notter is closed** (since 0.6.1): with sync set up, the phone also syncs about every 30
  minutes when it's online and the battery isn't low, so new notes, home-screen widgets and reminders from
  your other devices arrive without opening the app. Android picks the exact times and may wait longer to save
  battery. After **Force stop** in Android's settings it stops until you open Notter again. If such a sync
  would delete many notes, it waits and asks the next time you open Notter.
  **Settings → Sync → While Notter is closed** shows when it last ran and what it did (since 0.7). If it says
  Android may hold it back, tap **Allow Background Sync** and then **Allow**: Android then lets it run on time.
  (Same as setting Notter's battery use to **Unrestricted** in Android's Settings → Apps → Notter → Battery.)
- Works fully offline: changes wait and sync later.
- If the same note was edited on two devices, the changes are merged. If they can't be merged,
  you get both: the original and a copy named "Title (conflict – Device – date)". Text is never silently lost.
- Deleting a note on one device moves it to Recently Deleted everywhere. If a note is deleted for good
  on one device while another device was still using it, the other device moves it to its Recently
  Deleted instead of erasing it, so there's always a way back.
- **Safety stop:** if one sync would delete more than 10 of your notes (and more than a quarter of
  them, or more than 100), it deletes nothing and asks first: *"Sync wants to delete 143 notes"*.
  **Keep my notes** keeps them, and your other devices get them back; **Delete them** moves them to
  Recently Deleted. Everything else keeps syncing while it waits; the status at the bottom of the
  sidebar says *Needs your answer* until you choose. This also catches notes whose files vanished
  from the notes folder on one device (say, a cloud drive that came back empty).
- Pictures and files that sync brings to a Windows PC are marked as downloaded from the internet,
  so Office opens them in Protected View, as it does for email attachments.
- Passwords and keys are stored in your system's secure keychain (Android Keystore on phones). A saved
  password is only used for the server it was saved for: change the address or account and you type it again.

### End-to-end encryption (optional, off by default)
With encryption on, everything in your bucket is scrambled with your passphrase before it leaves the
device. Nobody, including you, can read the notes straight from the bucket any more: only Notter with
the same passphrase can. **If you forget the passphrase, the synced copy can't be recovered** (your
notes on each device are unaffected).

- New encrypted storage needs a passphrase of **at least 12 characters** (a few unrelated words work
  well); Settings shows how strong it is as you type. Storage set up earlier with a shorter one keeps
  working with it.
- The storage can't read or change your notes, and since 0.6 it can't slip in an old copy of a note
  either: Notter only takes a copy that is the newest it knows of.
- **Update all your devices to 0.6 together:** after the first sync from 0.6, devices still on 0.5
  stop syncing with "written by a newer version of Notter, update the app" (nothing is lost; they
  sync again once updated). Storage without encryption works with 0.5 and 0.6 side by side.

---

## Keys you must back up

Two secret keys were created for publishing Notter. They live in `~/.notter-keys/` inside Ubuntu (WSL)
and are also saved as GitHub secrets. **Copy that folder somewhere safe** (a password manager or a USB stick):

| File | What it's for | If you lose it |
|---|---|---|
| `notter-android-release.jks` + `android-keystore-password.txt` | Signs the Android app | Phones can't install updates over the old app; you'd have to uninstall it first (export your notes first!) |
| `notter-updater.key` + `updater-key-password.txt` | Signs desktop auto-updates | Existing installs stop auto-updating; you'd install the next version by hand |

---

## For developers

| Part | Technology | Where |
|---|---|---|
| App shell (windows, installers, Android) | [Tauri 2](https://v2.tauri.app) | `src-tauri/` |
| Screens and editor | Svelte 5 + TypeScript + Vite, TipTap editor | `src/` |
| Storage, search, sync, math | Rust library `notter-core` (no UI code) | `crates/notter-core/` |
| Android extras (share sheet, folder import, reminder alarms) | Kotlin | `src-tauri/gen/android/app/src/main/java/` |
| Release builds | GitHub Actions + tauri-action | `.github/workflows/release.yml` |
| Note fonts (Inter, Atkinson Hyperlegible Next, Lora, Nunito, Caveat; SIL Open Font License, from Fontsource 5.3.0) | woff2, Latin + Latin Extended | `src/assets/fonts/` (licences next to them) |

### One-time setup (Ubuntu, including WSL on Windows)

```sh
sudo apt update
sudo apt install -y libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev \
  libssl-dev libayatana-appindicator3-dev librsvg2-dev pkg-config nsis lld llvm clang
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
rustup target add x86_64-pc-windows-msvc aarch64-linux-android armv7-linux-androideabi
cargo install --locked cargo-xwin
npm install        # Node.js 22+
```

For Android builds, put a JDK 21 in `~/android/jdk` and the Android SDK (platform-tools, a platform,
NDK) in `~/android/sdk`; `scripts/android-build.sh` picks them up.

### Everyday commands

| Command | What it does |
|---|---|
| `npm run app:dev` | Runs **Notter Dev** with live reload (Linux; under WSL the window appears on the Windows desktop) |
| `npm run app:windows -- --run` | Builds the Windows `.exe` from Linux/WSL, copies it to `C:\Users\<you>\NotterDev\`, starts it |
| `npm run app:android` | Builds the Android test app (**Notter Dev**) `.apk` and copies it to `C:\Users\<you>\NotterDev\Notter Dev.apk` |
| `npm test` | Editor round-trip tests and UI helper tests |
| `npm run test:core` | Rust core tests (storage, search, sync, math) |
| `npm run check` | Type-checks the frontend |
| `cargo run --release -p notter-core --example bench -- <empty dir>` | The 10,000-note speed test |
| `npm run release -- 0.2.0` | Publishes version 0.2.0: GitHub builds every installer (about 15 minutes) and makes a Release. It shows as a pre-release while building and is offered as an update only once every installer is there |

**Notter Dev** (all local builds, computer and Android) uses its own name, app id, data folder and a
**sky-blue icon** (the real Notter is orange), so testing never touches the real app's notes. Its default
notes folder is `Documents/Notter Dev`. `npm run icons` regenerates both icons from `assets/`.

### Renaming the app

The name lives in one place: `productName` in `src-tauri/tauri.conf.json` (the development name is in
`src-tauri/tauri.dev.conf.json`). The window title and in-app name follow it automatically.
Never change `identifier` after the first real release: it decides where the app keeps its data and
lets updates install over the old version.
