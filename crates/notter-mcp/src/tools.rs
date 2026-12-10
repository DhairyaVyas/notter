//! The tools: their definitions (what the model sees) and what they do.
//!
//! Results are compact plain text / Markdown and always include note ids, so
//! the model can follow up with read_note or the editing tools.

use std::collections::BTreeMap;
use std::sync::Mutex;

use chrono::{Local, TimeZone};
use notter_core::library::clean_folder;
use notter_core::{Library, NoteMeta};
use serde_json::{Map, Value, json};

use crate::config::Current;
use crate::notes::{Found, Notes, find_note, is_locked, lock};

/// Tools that change notes: only listed (and only work) when edits are allowed.
pub const WRITE_TOOLS: &[&str] = &[
    "create_note",
    "append_to_note",
    "edit_note",
    "set_reminder",
    "add_countdown",
    "move_note",
    "pin_note",
];
const READ_TOOLS: &[&str] = &[
    "search_notes",
    "list_notes",
    "list_folders",
    "read_note",
    "list_reminders",
    "notter_guide",
];

/// What the write tools' descriptions say about Notter's Markdown.
const WRITING: &str = "Notter's own Markdown: \"- [ ] \" checklists, \"* \" bulleted and \"- \" dashed lists, \
                       ==highlight==, \"> [!NOTE]\" callouts, [[Note title]] links, #tags. Call notter_guide \
                       once for everything the user can add with \"/\" (columns, colours, formulas, diagrams, \
                       their date format and snippets). For a reminder or countdown use set_reminder or \
                       add_countdown: a date written in words gets no date pill and no notification.";

pub fn is_known(name: &str) -> bool {
    READ_TOOLS.contains(&name) || WRITE_TOOLS.contains(&name)
}

const EDITS_OFF: &str = "Editing notes is turned off. The user can allow it in Notter's settings \
                         (AI add-on: allow edits). Searching and reading notes still works.";

/// The tool definitions for `tools/list`, always in the same order.
pub fn definitions(allow_edits: bool) -> Vec<Value> {
    let local = Local::now();
    let now = local.format("%A %-d %B %Y, %H:%M");
    let today = local.format("%A %-d %B %Y");
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    let note_arg = json!({
        "type": "string",
        "description": "The note: its id (best, from search_notes or list_notes), its path inside the notes folder (e.g. \"Work/Plan.md\"), or its exact title."
    });
    let mut tools = vec![
        json!({
            "name": "search_notes",
            "title": "Search notes",
            "description": "Search the user's notes in Notter (titles and text). Matching ignores case and accents and finds partial words; every word of the query must appear in the note. Results come best first (title matches, then most recently edited), each with title, folder, last-edited date, id and a snippet. Use read_note with an id to get the full text. Notes in Recently Deleted are not searched.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Words to look for, e.g. \"dentist appointment\"." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20, "description": "Maximum number of results (default 20, max 100)." }
                },
                "required": ["query"],
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": "list_notes",
            "title": "List notes",
            "description": "List the user's notes, most recently edited first, with title, folder, last-edited date, id and a one-line preview. Use it to browse (e.g. \"my latest notes\" or everything in a folder); use search_notes to find notes about something.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": "Only notes in this folder and its subfolders, e.g. \"Work\" or \"Work/Meetings\" (see list_folders). Omit for all notes." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 50, "description": "Maximum number of notes (default 50, max 500)." },
                    "include_deleted": { "type": "boolean", "default": false, "description": "Also list notes in Recently Deleted." }
                },
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": "list_folders",
            "title": "List folders",
            "description": "List the folders of the user's notes with the number of notes in each. Subfolders are written as paths, e.g. \"Work/Meetings\".",
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": read_only
        }),
        json!({
            "name": "read_note",
            "title": "Read note",
            "description": "Read one note in full: its Markdown text plus title, folder, created and updated dates, pinned state and id.",
            "inputSchema": {
                "type": "object",
                "properties": { "note": note_arg },
                "required": ["note"],
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": "list_reminders",
            "title": "List reminders",
            "description": "List the reminders in the user's notes that aren't ticked off, soonest first: when, the reminder's line and its note (title, folder, id). Includes ones whose time has passed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 50, "description": "Maximum number of reminders (default 50, max 500)." }
                },
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": "notter_guide",
            "title": "How to write in Notter",
            "description": "How every feature of Notter's \"/\" menu is written in a note (headings, the four list types, tables, callouts, columns, highlights and text colours, note links, dates in the user's format, reminders, countdowns, math, formulas, diagrams) and the user's own snippets. Read it before adding anything beyond plain text and checklists.",
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": read_only
        }),
    ];
    if allow_edits {
        tools.extend([
            json!({
                "name": "create_note",
                "title": "Create note",
                "description": format!("Create a new note in Notter. The first line of the text becomes the note's title, so start with it (e.g. \"# Packing list\"). Write Markdown: headings, lists, \"- [ ] \" checklists, **bold**, tables, links. Returns the new note's id. {WRITING}"),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "The whole note as Markdown; its first line is the title." },
                        "folder": { "type": "string", "description": "Folder to put the note in, e.g. \"Work\" or \"Work/Meetings\" (created if it doesn't exist). Omit for the top level." }
                    },
                    "required": ["text"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
            }),
            json!({
                "name": "append_to_note",
                "title": "Append to note",
                "description": format!("Add text to the end of an existing note as new paragraph(s), leaving the rest of the note unchanged. Good for adding items, a log entry or a summary. {WRITING}"),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "note": note_arg,
                        "text": { "type": "string", "description": "Markdown to add at the end of the note." }
                    },
                    "required": ["note", "text"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
            }),
            json!({
                "name": "edit_note",
                "title": "Edit note",
                "description": format!("Change part of a note by exact find-and-replace in its Markdown text. Call read_note first and copy `find` exactly from its text (including Markdown such as **, \"- [ ] \" or #). `find` must occur exactly once in the note: include more surrounding words if it occurs several times. An empty `replace` removes the text. Changing the first line renames the note. {WRITING}"),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "note": note_arg,
                        "find": { "type": "string", "description": "Exact text currently in the note (must occur exactly once)." },
                        "replace": { "type": "string", "description": "The new text to put in its place (empty to remove it)." }
                    },
                    "required": ["note", "find", "replace"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false }
            }),
            json!({
                "name": "set_reminder",
                "title": "Set reminder",
                "description": format!("Set a reminder in a note, the way Notter's /remind does: Notter shows it as a date pill that stays up to date (\"Tomorrow, 14:30\"), lists it under Reminders and shows a notification at that time (on the user's computers and, after a sync, their phone). Either add a new line (`text`, by default a checklist item, so ticking it marks it done) or put the reminder on an existing line (`line`; a reminder already there moves to the new time). It's now {now} in the user's local time."),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "note": note_arg,
                        "when": { "type": "string", "description": "The user's local date and time, 24-hour: \"2026-12-09 14:30\". A date alone (\"2026-12-09\") goes off at 09:00." },
                        "text": { "type": "string", "description": "What to remind the user of, as a new line (e.g. \"Review the CPO sections\"). Leave out the date: the tool adds it." },
                        "line": { "type": "string", "description": "Instead of `text`: part of an existing line to put the reminder on, copied exactly from read_note (it must occur once in the note; not the title)." },
                        "remove": { "type": "string", "description": "With `line`: text on that line the reminder replaces, typically a date written in words (\"by Wed Dec 9, 12:00 pm\"), copied exactly." },
                        "position": { "type": "string", "enum": ["top", "end"], "default": "end", "description": "With `text`: right below the title, or at the end of the note (default)." },
                        "checklist": { "type": "boolean", "description": "With `text`: a \"- [ ] \" checklist item or a plain line. Default: a checklist item, but a plain line with `repeat` (a repeating checklist item is a to-do: it goes off once, and ticking it moves it to the next time)." },
                        "repeat": { "type": "string", "description": "Makes it repeat: \"every day\", \"every weekday\" (Monday to Friday), \"every week\", \"every 2 weeks\", \"every month\" or \"every year\", starting at `when`." }
                    },
                    "required": ["note", "when"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
            }),
            json!({
                "name": "add_countdown",
                "title": "Add countdown",
                "description": format!("Add a countdown to a day (and optionally a time), the way Notter's /countdown does: a pill with the date that counts down live (\"16d 4h 23m 10s\"), and a notification when it reaches zero (at 09:00 that day without a time). Either a new line (`text`) or on an existing line (`line`). Today is {today}."),
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "note": note_arg,
                        "date": { "type": "string", "description": "The day, e.g. \"2026-12-25\", or the day and time (24-hour, local), e.g. \"2026-12-25 18:00\". A day alone counts down to its start (00:00)." },
                        "text": { "type": "string", "description": "What it counts down to, as a new line (e.g. \"Christmas\")." },
                        "line": { "type": "string", "description": "Instead of `text`: part of an existing line to put it on, copied exactly from read_note." },
                        "remove": { "type": "string", "description": "With `line`: text on that line the countdown replaces (a date written in words)." },
                        "position": { "type": "string", "enum": ["top", "end"], "default": "end", "description": "With `text`: below the title, or at the end (default)." }
                    },
                    "required": ["note", "date"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
            }),
            json!({
                "name": "move_note",
                "title": "Move note",
                "description": "Move a note to another folder (created if it doesn't exist), like Notter's Move to…. An empty folder moves it to the top level.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "note": note_arg,
                        "folder": { "type": "string", "description": "The folder, e.g. \"Work\" or \"Work/Meetings\" (see list_folders); \"\" for the top level." }
                    },
                    "required": ["note", "folder"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
            }),
            json!({
                "name": "pin_note",
                "title": "Pin note",
                "description": "Pin a note to the top of Notter's lists, or unpin it.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "note": note_arg,
                        "pinned": { "type": "boolean", "default": true, "description": "true to pin (default), false to unpin." }
                    },
                    "required": ["note"],
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
            }),
        ]);
    }
    tools
}

/// Runs a tool. `Ok` is the result text; `Err` is a message for the model
/// (sent back as a result with `isError: true`).
pub fn call(
    name: &str,
    args: &Map<String, Value>,
    current: &Current,
    notes: &Mutex<Notes>,
) -> Result<String, String> {
    if WRITE_TOOLS.contains(&name) && !current.allow_edits {
        return Err(EDITS_OFF.into());
    }
    let dir = current.notes_dir.as_ref().map_err(Clone::clone)?;
    let mut notes = lock(notes);
    let lib = notes.get(dir)?;
    match name {
        "search_notes" => search_notes(lib, args),
        "list_notes" => list_notes(lib, args),
        "list_folders" => Ok(list_folders(lib)),
        "read_note" => read_note(lib, args),
        "list_reminders" => list_reminders(lib, args),
        "notter_guide" => Ok(crate::guide::current(&current.prefs)),
        "create_note" => create_note(lib, args),
        "append_to_note" => append_to_note(lib, args),
        "edit_note" => edit_note(lib, args),
        "set_reminder" => set_marker(lib, args, false, &current.prefs),
        "add_countdown" => set_marker(lib, args, true, &current.prefs),
        "move_note" => move_note(lib, args),
        "pin_note" => pin_note(lib, args),
        _ => Err(format!("Unknown tool: {name}")),
    }
}

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

fn opt_str<'a>(args: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{name}` must be a string.")),
    }
}

fn req_str<'a>(args: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    opt_str(args, name)?.ok_or_else(|| format!("Missing required argument `{name}`."))
}

fn opt_limit(
    args: &Map<String, Value>,
    name: &str,
    default: usize,
    max: usize,
) -> Result<usize, String> {
    let n = match args.get(name) {
        None | Some(Value::Null) => return Ok(default),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(_) => None,
    };
    match n {
        Some(n) if n.is_finite() && n >= 1.0 => Ok((n as usize).min(max)),
        _ => Err(format!("`{name}` must be a whole number from 1 to {max}.")),
    }
}

fn opt_bool(args: &Map<String, Value>, name: &str) -> Result<bool, String> {
    opt_bool_or(args, name, false)
}

fn opt_bool_or(args: &Map<String, Value>, name: &str, default: bool) -> Result<bool, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("true") => Ok(true),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("false") => Ok(false),
        Some(_) => Err(format!("`{name}` must be true or false.")),
    }
}

/// Text from the model, with Windows line endings normalized like note bodies.
fn text_arg(args: &Map<String, Value>, name: &str) -> Result<String, String> {
    Ok(req_str(args, name)?
        .replace("\r\n", "\n")
        .replace('\r', "\n"))
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

fn fmt_time(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "unknown".into())
}

fn title_of(m: &NoteMeta) -> &str {
    if m.title.is_empty() {
        "(untitled)"
    } else {
        &m.title
    }
}

fn folder_of(folder: &str) -> &str {
    if folder.is_empty() {
        "top level"
    } else {
        folder
    }
}

/// "Title (locked)" + a line with id, folder, date and flags.
fn note_entry(m: &NoteMeta, locked: bool) -> String {
    let mut s = String::from(title_of(m));
    if locked {
        s.push_str(" (locked)");
    }
    s.push_str(&format!(
        "\n   id: {} · folder: {} · edited: {}",
        m.id,
        folder_of(&m.folder),
        fmt_time(m.updated)
    ));
    if m.pinned {
        s.push_str(" · pinned");
    }
    if m.deleted.is_some() {
        s.push_str(" · in Recently Deleted");
    }
    s
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
}

// ---------------------------------------------------------------------------
// Finding the note a tool is about
// ---------------------------------------------------------------------------

fn resolve(lib: &Library, query: &str) -> Result<NoteMeta, String> {
    let metas: Vec<&NoteMeta> = lib.metas().collect();
    match find_note(&metas, query) {
        Found::One(m) => Ok(m.clone()),
        Found::Many(many) => {
            let mut s = format!(
                "Several notes match {}. Call again with one of these ids:\n",
                quoted(query.trim())
            );
            for m in many.iter().take(20) {
                s.push_str(&format!("- {}\n", note_entry(m, false)));
            }
            Err(s.trim_end().to_string())
        }
        Found::Nothing(similar) => {
            let mut s = format!(
                "No note matches {}. Use search_notes or list_notes to find the note's id.",
                quoted(query.trim())
            );
            if !similar.is_empty() {
                s.push_str(" Notes with similar titles:\n");
                for m in similar {
                    s.push_str(&format!("- {}\n", note_entry(m, false)));
                }
            }
            Err(s.trim_end().to_string())
        }
    }
}

/// Resolves a note that is about to be changed: not locked, not deleted.
fn resolve_for_edit(lib: &Library, query: &str) -> Result<NoteMeta, String> {
    let m = resolve(lib, query)?;
    if is_locked(lib, &m) {
        return Err(format!(
            "This note is locked in Notter ({}, id {}). Locked notes can't be changed here.",
            quoted(title_of(&m)),
            m.id
        ));
    }
    if m.deleted.is_some() {
        return Err(format!(
            "This note ({}, id {}) is in Recently Deleted. The user can restore it in Notter first.",
            quoted(title_of(&m)),
            m.id
        ));
    }
    Ok(m)
}

// ---------------------------------------------------------------------------
// Read tools
// ---------------------------------------------------------------------------

fn search_notes(lib: &Library, args: &Map<String, Value>) -> Result<String, String> {
    let query = req_str(args, "query")?.trim();
    let limit = opt_limit(args, "limit", 20, 100)?;
    if query.is_empty() {
        return Err("`query` is empty: give one or more words to search for.".into());
    }
    let hits = lib
        .search(query)
        .map_err(|e| format!("Search failed: {e}"))?;
    let mut shown = Vec::new();
    let mut total = 0;
    for hit in hits {
        let Some(m) = lib.get(&hit.id).filter(|m| m.deleted.is_none()) else {
            continue;
        };
        if shown.len() < limit {
            let locked = is_locked(lib, m);
            // A locked note's text is encrypted: only its title can really match.
            if locked && !hit.title_match {
                continue;
            }
            shown.push((m, hit.snippet, locked));
        }
        total += 1;
    }
    if shown.is_empty() {
        return Ok(format!("No notes match {}.", quoted(query)));
    }
    let mut out = if total > shown.len() {
        format!(
            "{total} notes match {} (showing the first {}):\n",
            quoted(query),
            shown.len()
        )
    } else if total == 1 {
        format!("1 note matches {}:\n", quoted(query))
    } else {
        format!("{total} notes match {}:\n", quoted(query))
    };
    for (i, (m, snippet, locked)) in shown.into_iter().enumerate() {
        out.push_str(&format!("\n{}. {}", i + 1, note_entry(m, locked)));
        let text = snippet.unwrap_or_else(|| m.preview.clone());
        if !locked && !text.trim().is_empty() {
            out.push_str(&format!("\n   {}", one_line(&text)));
        }
    }
    Ok(out)
}

fn list_notes(lib: &Library, args: &Map<String, Value>) -> Result<String, String> {
    let limit = opt_limit(args, "limit", 50, 500)?;
    let include_deleted = opt_bool(args, "include_deleted")?;
    let folder = match opt_str(args, "folder")? {
        Some(f) if !clean_folder(f).is_empty() => {
            Some(existing_folder(lib, &clean_folder(f)).ok_or_else(|| {
                format!(
                    "There is no folder named {}. Use list_folders to see the folders.",
                    quoted(f.trim())
                )
            })?)
        }
        _ => None,
    };
    let in_folder = |m: &&NoteMeta| match &folder {
        None => true,
        Some(f) => m.folder == *f || m.folder.starts_with(&format!("{f}/")),
    };
    let mut notes: Vec<&NoteMeta> = lib
        .metas()
        .filter(|m| include_deleted || m.deleted.is_none())
        .filter(in_folder)
        .collect();
    notes.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));

    let place = match &folder {
        Some(f) => format!(" in {} (and its subfolders)", quoted(f)),
        None => String::new(),
    };
    if notes.is_empty() {
        return Ok(format!("No notes{place}."));
    }
    let total = notes.len();
    let mut out = if total > limit {
        format!("{total} notes{place}, most recently edited first (showing {limit}):\n")
    } else {
        format!(
            "{total} note{}{place}, most recently edited first:\n",
            if total == 1 { "" } else { "s" }
        )
    };
    for (i, m) in notes.into_iter().take(limit).enumerate() {
        let locked = is_locked(lib, m);
        out.push_str(&format!("\n{}. {}", i + 1, note_entry(m, locked)));
        if !locked && !m.preview.is_empty() {
            out.push_str(&format!("\n   {}", m.preview));
        }
    }
    Ok(out)
}

/// The folder's path as it exists (matched case-insensitively), if it does.
fn existing_folder(lib: &Library, wanted: &str) -> Option<String> {
    let folders = lib.folders();
    if folders.iter().any(|f| f == wanted) {
        return Some(wanted.to_string());
    }
    let lower = wanted.to_lowercase();
    folders.into_iter().find(|f| f.to_lowercase() == lower)
}

fn list_folders(lib: &Library) -> String {
    let mut counts: BTreeMap<String, usize> = lib.folders().into_iter().map(|f| (f, 0)).collect();
    let mut top = 0;
    let mut deleted = 0;
    for m in lib.metas() {
        if m.deleted.is_some() {
            deleted += 1;
        } else if m.folder.is_empty() {
            top += 1;
        } else {
            *counts.entry(m.folder.clone()).or_default() += 1;
        }
    }
    let plural = |n: usize| {
        if n == 1 {
            "1 note".to_string()
        } else {
            format!("{n} notes")
        }
    };
    let mut out = format!(
        "{} folder{} (notes directly inside each; subfolders are paths):\n- (top level): {}",
        counts.len(),
        if counts.len() == 1 { "" } else { "s" },
        plural(top)
    );
    for (folder, n) in &counts {
        out.push_str(&format!("\n- {folder}: {}", plural(*n)));
    }
    if deleted > 0 {
        out.push_str(&format!("\nRecently Deleted: {}", plural(deleted)));
    }
    out
}

fn read_note(lib: &Library, args: &Map<String, Value>) -> Result<String, String> {
    let m = resolve(lib, req_str(args, "note")?)?;
    if is_locked(lib, &m) {
        return Err(format!(
            "This note is locked in Notter ({}, id {}). Its text is password-protected and can't be read here.",
            quoted(title_of(&m)),
            m.id
        ));
    }
    let doc = lib
        .read(&m.id)
        .map_err(|e| format!("Couldn't read the note: {e}"))?;
    let mut out = format!(
        "Title: {}\nFolder: {}\nPath: {}\nCreated: {}\nUpdated: {}\nPinned: {}\nId: {}\n",
        title_of(&m),
        folder_of(&m.folder),
        m.path,
        fmt_time(m.created),
        fmt_time(m.updated),
        if m.pinned { "yes" } else { "no" },
        m.id
    );
    if let Some(d) = m.deleted {
        out.push_str(&format!(
            "In Recently Deleted since {} (from folder: {})\n",
            fmt_time(d),
            folder_of(&m.folder)
        ));
    }
    out.push('\n');
    if doc.body.trim().is_empty() {
        out.push_str("(This note is empty.)");
    } else {
        out.push_str(&doc.body);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Write tools
// ---------------------------------------------------------------------------

fn create_note(lib: &mut Library, args: &Map<String, Value>) -> Result<String, String> {
    let text = text_arg(args, "text")?;
    if text.trim().is_empty() {
        return Err("`text` is empty: give the note at least a title line.".into());
    }
    let wanted = opt_str(args, "folder")?.unwrap_or("").trim();
    let folder = clean_folder(wanted);
    if folder.is_empty() && !wanted.trim_matches(['/', '\\']).is_empty() {
        return Err(format!(
            "{} can't be used as a folder name.",
            quoted(wanted)
        ));
    }
    // Reuse an existing folder's spelling ("work" -> "Work").
    let folder = existing_folder(lib, &folder).unwrap_or(folder);
    let m = lib
        .create(&folder, &text)
        .map_err(|e| format!("Couldn't create the note: {e}"))?;
    Ok(format!(
        "Created note {} (id: {}) in folder: {}.",
        quoted(title_of(&m)),
        m.id,
        folder_of(&m.folder)
    ))
}

fn append_to_note(lib: &mut Library, args: &Map<String, Value>) -> Result<String, String> {
    let m = resolve_for_edit(lib, req_str(args, "note")?)?;
    let text = text_arg(args, "text")?;
    let addition = text.trim_matches('\n');
    if addition.trim().is_empty() {
        return Err("`text` is empty: nothing to append.".into());
    }
    let body = lib
        .read(&m.id)
        .map_err(|e| format!("Couldn't read the note: {e}"))?
        .body;
    let mut new_body = body.trim_end_matches('\n').to_string();
    if !new_body.is_empty() {
        new_body.push_str("\n\n");
    }
    new_body.push_str(addition);
    new_body.push('\n');
    let saved = lib
        .save_body(&m.id, &new_body)
        .map_err(|e| format!("Couldn't save the note: {e}"))?;
    Ok(format!(
        "Appended to {} (id: {}).",
        quoted(title_of(&saved)),
        saved.id
    ))
}

/// How often `needle` occurs in `hay`, counting overlaps, stopping at 2.
fn occurrences(hay: &str, needle: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while let Some(pos) = hay[start..].find(needle) {
        count += 1;
        if count == 2 {
            break;
        }
        let at = start + pos;
        start = at + hay[at..].chars().next().map_or(1, char::len_utf8);
    }
    count
}

fn edit_note(lib: &mut Library, args: &Map<String, Value>) -> Result<String, String> {
    let m = resolve_for_edit(lib, req_str(args, "note")?)?;
    let find = text_arg(args, "find")?;
    let replace = text_arg(args, "replace")?;
    if find.is_empty() {
        return Err("`find` is empty: copy the exact text to change from read_note.".into());
    }
    let body = lib
        .read(&m.id)
        .map_err(|e| format!("Couldn't read the note: {e}"))?
        .body;
    match occurrences(&body, &find) {
        0 => {
            return Err(format!(
                "`find` doesn't occur in {} (id: {}). Call read_note and copy the text exactly, including Markdown (**, - [ ], #) and line breaks.",
                quoted(title_of(&m)),
                m.id
            ));
        }
        1 => {}
        _ => {
            return Err(format!(
                "`find` occurs more than once in {} (id: {}). Include more of the surrounding text so it matches exactly one place.",
                quoted(title_of(&m)),
                m.id
            ));
        }
    }
    let new_body = body.replacen(&find, &replace, 1);
    let saved = lib
        .save_body(&m.id, &new_body)
        .map_err(|e| format!("Couldn't save the note: {e}"))?;
    let renamed = if saved.title != m.title {
        format!(" Its title is now {}.", quoted(title_of(&saved)))
    } else {
        String::new()
    };
    Ok(format!(
        "Edited {} (id: {}).{renamed}",
        quoted(title_of(&m)),
        saved.id
    ))
}

// ---------------------------------------------------------------------------
// Reminders, countdowns, moving and pinning
// ---------------------------------------------------------------------------

fn list_reminders(lib: &Library, args: &Map<String, Value>) -> Result<String, String> {
    let limit = opt_limit(args, "limit", 50, 500)?;
    let now = Local::now().naive_local();
    let all = lib
        .reminders(now)
        .map_err(|e| format!("Couldn't read the reminders: {e}"))?;
    if all.is_empty() {
        return Ok("No reminders. Add one with set_reminder.".into());
    }
    let mut out = format!("Reminders not ticked off ({}), soonest first:\n", all.len());
    for r in all.iter().take(limit) {
        let when = r
            .due_at()
            .map(|d| {
                let past = if d < now { " (passed)" } else { "" };
                format!("{}{past}", d.format("%a %-d %b %Y, %H:%M"))
            })
            .unwrap_or_else(|| r.due.clone());
        let when = if r.repeat.is_empty() {
            when
        } else if r.todo {
            format!(
                "{when} (to-do, repeats {}: ticking it moves it to the next time)",
                r.repeat
            )
        } else {
            format!("{when} (next time; repeats {})", r.repeat)
        };
        let title = if r.title.is_empty() {
            "(untitled)"
        } else {
            &r.title
        };
        out.push_str(&format!(
            "- {when}: {} — in {} (folder: {}, id: {})\n",
            one_line(&r.text),
            quoted(title),
            folder_of(&r.folder),
            r.id
        ));
    }
    if all.len() > limit {
        out.push_str(&format!("…and {} more.\n", all.len() - limit));
    }
    Ok(out)
}

/// set_reminder (`countdown` = false) and add_countdown.
fn set_marker(
    lib: &mut Library,
    args: &Map<String, Value>,
    countdown: bool,
    prefs: &crate::config::Prefs,
) -> Result<String, String> {
    use crate::reminder::{Place, describe, parse_when, with_reminder};
    let m = resolve_for_edit(lib, req_str(args, "note")?)?;
    let mut when = parse_when(req_str(args, if countdown { "date" } else { "when" })?)?;
    when.countdown = countdown;
    if !countdown && let Some(rule) = opt_str(args, "repeat")? {
        let rule = rule.trim();
        let full = if rule.to_ascii_lowercase().starts_with("every") {
            rule.to_string()
        } else {
            format!("every {rule}")
        };
        match notter_core::reminders::Repeat::parse(&full) {
            Some((r, len)) if len == full.len() => when.repeat = Some(r),
            _ => {
                return Err(format!(
                    "`repeat` must be like \"every day\", \"every weekday\", \"every week\", \"every 2 weeks\", \"every month\" or \"every year\", not {}.",
                    quoted(rule)
                ));
            }
        }
    }
    let now = Local::now().naive_local();
    if !countdown && when.due() < now - chrono::Duration::minutes(1) {
        return Err(format!(
            "{} has already passed (it's now {} in the user's local time). Use a later date and time.",
            when.due().format("%a %-d %b %Y, %H:%M"),
            now.format("%a %-d %b %Y, %H:%M")
        ));
    }
    let text = opt_str(args, "text")?;
    let line = opt_str(args, "line")?;
    let place = match (text, line) {
        (Some(_), Some(_)) => {
            return Err(
                "Give either `text` (a new line) or `line` (an existing line), not both.".into(),
            );
        }
        (None, None) => {
            return Err(
                "Give `text` for a new line, or `line` to put it on an existing line.".into(),
            );
        }
        (Some(text), None) => Place::New {
            text,
            top: match opt_str(args, "position")?.unwrap_or("end") {
                "top" => true,
                "end" => false,
                other => {
                    return Err(format!(
                        "`position` must be \"top\" or \"end\", not {}.",
                        quoted(other)
                    ));
                }
            },
            // A repeating reminder on a checklist line goes off only until
            // ticked, so a plain line by default.
            checklist: !countdown && opt_bool_or(args, "checklist", when.repeat.is_none())?,
        },
        (None, Some(find)) => Place::Line {
            find,
            remove: opt_str(args, "remove")?,
        },
    };
    let body = lib
        .read(&m.id)
        .map_err(|e| format!("Couldn't read the note: {e}"))?
        .body;
    let (new_body, shown) = with_reminder(&body, when, &place)?;
    let saved = lib
        .save_body(&m.id, &new_body)
        .map_err(|e| format!("Couldn't save the note: {e}"))?;
    let what = if shown.is_empty() {
        String::new()
    } else {
        format!(" {}", quoted(&shown))
    };
    let mut out = format!(
        "{}{what} in {} (id: {}): {}. It shows as a date pill in Notter.",
        if countdown {
            "Added a countdown"
        } else {
            "Set a reminder"
        },
        quoted(title_of(&saved)),
        saved.id,
        describe(when, now)
    );
    out.push_str(match (countdown, prefs.reminder_notifications, prefs.countdown_notifications) {
        (false, true, _) if when.repeat.is_some() => {
            " Notter will show a notification each time (on a checklist line: once, and ticking it moves it to the next time)."
        }
        (false, true, _) => " Notter will show a notification then.",
        (false, false, _) => {
            " Reminder notifications are turned off in Notter's settings, so it only shows in the note and in Reminders."
        }
        (true, true, true) => " Notter will show a notification when it reaches zero.",
        (true, _, _) => " Countdown notifications are turned off in Notter's settings.",
    });
    Ok(out)
}

fn move_note(lib: &mut Library, args: &Map<String, Value>) -> Result<String, String> {
    let m = resolve_for_edit(lib, req_str(args, "note")?)?;
    let wanted = req_str(args, "folder")?.trim();
    let folder = clean_folder(wanted);
    if folder.is_empty() && !wanted.trim_matches(['/', '\\']).is_empty() {
        return Err(format!(
            "{} can't be used as a folder name.",
            quoted(wanted)
        ));
    }
    let folder = existing_folder(lib, &folder).unwrap_or(folder);
    if folder == m.folder {
        return Ok(format!(
            "{} (id: {}) is already in folder: {}.",
            quoted(title_of(&m)),
            m.id,
            folder_of(&folder)
        ));
    }
    let moved = lib
        .move_note(&m.id, &folder)
        .map_err(|e| format!("Couldn't move the note: {e}"))?;
    Ok(format!(
        "Moved {} (id: {}) to folder: {}.",
        quoted(title_of(&moved)),
        moved.id,
        folder_of(&moved.folder)
    ))
}

fn pin_note(lib: &mut Library, args: &Map<String, Value>) -> Result<String, String> {
    let m = resolve_for_edit(lib, req_str(args, "note")?)?;
    let pinned = opt_bool_or(args, "pinned", true)?;
    let saved = lib
        .set_pinned(&m.id, pinned)
        .map_err(|e| format!("Couldn't change the note: {e}"))?;
    Ok(format!(
        "{} {} (id: {}).",
        if pinned { "Pinned" } else { "Unpinned" },
        quoted(title_of(&saved)),
        saved.id
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_overlapping_occurrences() {
        assert_eq!(occurrences("abc", "x"), 0);
        assert_eq!(occurrences("abc", "b"), 1);
        assert_eq!(occurrences("aaa", "aa"), 2);
        assert_eq!(occurrences("é é", "é"), 2);
    }

    #[test]
    fn argument_checks() {
        let args = json!({ "limit": 500, "s": "x", "n": 3, "b": true, "neg": 0, "txt": "7" });
        let args = args.as_object().unwrap();
        assert_eq!(opt_limit(args, "limit", 20, 100), Ok(100));
        assert_eq!(opt_limit(args, "missing", 20, 100), Ok(20));
        assert_eq!(opt_limit(args, "txt", 20, 100), Ok(7));
        assert!(opt_limit(args, "neg", 20, 100).is_err());
        assert!(opt_limit(args, "s", 20, 100).is_err());
        assert_eq!(req_str(args, "s"), Ok("x"));
        assert!(req_str(args, "n").unwrap_err().contains("must be a string"));
        assert!(
            req_str(args, "missing")
                .unwrap_err()
                .contains("Missing required")
        );
        assert_eq!(opt_bool(args, "b"), Ok(true));
        assert_eq!(opt_bool(args, "missing"), Ok(false));
        assert!(opt_bool(args, "n").is_err());
    }

    #[test]
    fn edit_tools_only_when_allowed() {
        let names = |allow| -> Vec<String> {
            definitions(allow)
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(false), READ_TOOLS);
        assert_eq!(names(true), [READ_TOOLS, WRITE_TOOLS].concat());
        for t in definitions(true) {
            assert_eq!(t["inputSchema"]["type"], "object");
            assert!(t["description"].as_str().unwrap().len() > 40);
        }
    }
}
