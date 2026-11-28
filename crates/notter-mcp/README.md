# notter-mcp: Notter's AI add-on

A small, separate program that lets Claude (the Claude desktop app, Claude
Code, or any other [MCP](https://modelcontextprotocol.io) client) search and
read your Notter notes, and, if you allow it, create and edit them. It is an
MCP server that talks over stdin/stdout. It uses no network, never deletes
notes, and writes only to your notes folder and its own search-index folder.

Notter downloads it on demand into `<Notter app data>/addons/notter-mcp`
(`notter-mcp.exe` on Windows). The app data folder is:

| OS | Folder |
|---|---|
| Windows | `%APPDATA%\io.github.dhairyavyas.notter` |
| macOS | `~/Library/Application Support/io.github.dhairyavyas.notter` |
| Linux | `~/.local/share/io.github.dhairyavyas.notter` |

## Tools

| Tool | What it does |
|---|---|
| `search_notes { query, limit? }` | Full-text search (case/accent-insensitive, partial words). Title, folder, last edited, id and a snippet per hit. Default 20 results, max 100. |
| `list_notes { folder?, limit?, include_deleted? }` | Notes, most recently edited first (default 50). `folder` includes its subfolders. |
| `list_folders {}` | Folder paths with note counts. |
| `read_note { note }` | Full Markdown plus title, folder, path, created, updated, pinned and id. `note` is an id, a path like `Work/Plan.md`, or an exact title. |
| `create_note { text, folder? }` | New note; the first line is the title. *Edits only.* |
| `append_to_note { note, text }` | Adds paragraph(s) at the end. *Edits only.* |
| `edit_note { note, find, replace }` | Exact find-and-replace; `find` must occur exactly once. *Edits only.* |

The three editing tools exist only when edits are allowed (`--allow-edits`, or
"allow AI edits" in Notter). If edits are turned off while the server runs,
they disappear from the tool list (clients are notified), and calls to them
return an error. Notes in Recently Deleted are left out of search and lists.
Password-locked notes show only their title, marked "(locked)", and can't be
read or changed. There is no delete tool.

## Flags

```
notter-mcp [--notes <folder>] [--settings <settings.json>] [--allow-edits] [--index-dir <folder>]
```

- `--notes <folder>`: the notes folder. Without it, the folder chosen in Notter
  is used (`notesFolder` in Notter's `settings.json`).
- `--settings <file>`: Notter's `settings.json`. Default when `--notes` isn't
  given: `../settings.json` next to the program, which is the app's own
  settings when the program sits in `<app data>/addons/`. Only `notesFolder`
  and `aiAllowEdits` are read. The file is read again for every tool call, so
  changes in Notter apply without restarting anything.
- `--allow-edits`: allow creating and editing notes regardless of the app's
  setting. Without it, editing follows `aiAllowEdits` (off by default), or is
  off when only `--notes` is given.
- `--index-dir <folder>`: where the search index is kept (default: `index/`
  next to the program). One SQLite file per notes folder, named after a hash of
  its path, so starting up doesn't have to read every note again. You can
  delete it at any time; it is rebuilt.
- `--help`, `--version`.

Logs go to stderr. Claude Desktop saves them as `mcp-server-notter.log` in its
logs folder.

## Connect it to Claude

Notter can set this up for you. To do it by hand, use the path where the
program is installed (examples below use the default install location).

### Claude Desktop

Open Settings, go to Developer, then Edit Config. Add this to
`claude_desktop_config.json` and restart Claude Desktop:

```json
{
  "mcpServers": {
    "notter": {
      "command": "C:\\Users\\you\\AppData\\Roaming\\io.github.dhairyavyas.notter\\addons\\notter-mcp.exe",
      "args": []
    }
  }
}
```

On macOS, use
`/Users/you/Library/Application Support/io.github.dhairyavyas.notter/addons/notter-mcp`.
To point it at a folder yourself, use
`"args": ["--notes", "C:\\Users\\you\\Documents\\Notter"]`.

### Claude Code

```sh
claude mcp add --scope user notter -- "/path/to/addons/notter-mcp"
# a specific folder, with editing allowed:
claude mcp add --scope user notter -- "/path/to/notter-mcp" --notes ~/Documents/Notter --allow-edits
```

Claude Code's own options (`--scope`, `--env`, `--transport`) go before the
name, and everything after `--` is the command and its arguments. Use
`claude mcp list` to check it, or `/mcp` inside Claude Code.

## Protocol

Hand-written JSON-RPC 2.0 over stdio, one message per line. It supports both
the current stateless MCP revision **2026-07-28** (per-request `_meta`,
`server/discover`, `subscriptions/listen` for tool-list changes) and the
handshake-based revisions **2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05**
(`initialize`, `notifications/initialized`, `ping`, `notifications/tools/list_changed`).

## Building

```sh
cargo build -p notter-mcp --release
cargo xwin build -p notter-mcp --release --target x86_64-pc-windows-msvc   # Windows, from Linux/WSL
cargo test -p notter-mcp
```

Build it with `-p notter-mcp` on its own. That way notter-core is compiled
without its `sync` and `math` features, which keeps the binary small.
