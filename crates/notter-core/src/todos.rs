//! Open to-dos across notes (the sidebar's To-dos list), and ticking one
//! from there.
//!
//! A to-do is an unticked checklist item (`- [ ] Call the dentist`, also in
//! quotes and numbered lists; not in code blocks). Its due time is the
//! reminder on its line, if any. Ticking one from the list writes `[x]` in
//! the note, or, for a repeating reminder (`⏰ … 🔁 every week`), moves the
//! reminder to its next time and leaves the box unticked, like the editor.

use chrono::NaiveDateTime;
use serde::Serialize;

use crate::Result;
use crate::library::{Library, NoteMeta};
use crate::note::HAS_TODO;
use crate::reminders::{self, DUE_FORMAT, Kind, Marker, REMINDER, REPEAT};

/// Most to-dos listed (the first ones, note by note).
const MAX_TODOS: usize = 5000;

/// An unticked checklist item of a note.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    /// The note's id.
    pub id: String,
    pub title: String,
    pub folder: String,
    /// Its line in the note's body (from 0).
    pub line: usize,
    /// As plain text, without the reminders and countdowns on it.
    pub text: String,
    /// When the reminder on its line goes off ([`DUE_FORMAT`]), if there is one.
    pub due: Option<String>,
    /// That reminder has a time.
    pub timed: bool,
    /// Its repeat rule ("every week"), or "".
    pub repeat: String,
}

/// An open item: its line number, its text, and the first reminder on it.
struct Item {
    line: usize,
    text: String,
    reminder: Option<Marker>,
}

/// The unticked checklist items of a body, in order (none in code blocks).
fn open_items(md: &str) -> Vec<Item> {
    let mut out = Vec::new();
    let mut fence = false;
    for (n, line) in md.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || reminders::checkbox(line) != (true, false) {
            continue;
        }
        let (text, reminder) = line_text(line);
        out.push(Item {
            line: n,
            text,
            reminder,
        });
    }
    out
}

/// A line as plain text without its markers, and its first reminder.
fn line_text(line: &str) -> (String, Option<Marker>) {
    let markers = reminders::scan(line);
    let mut text = String::with_capacity(line.len());
    let mut last = 0;
    for m in &markers {
        text.push_str(&line[last..m.range.start]);
        last = m.range.end;
    }
    text.push_str(&line[last..]);
    let reminder = markers.into_iter().find(|m| m.kind == Kind::Reminder);
    (reminders::plain_line(&text), reminder)
}

/// The note's body with the to-do on line `line` (whose text is `text`, as
/// [`Library::todos`] gave it) ticked: `[x]`, or for a repeating reminder
/// its next time after `now` (or after the one written, if that's still to
/// come). None when that line isn't that open to-do any more.
pub fn tick(md: &str, line: usize, text: &str, now: NaiveDateTime) -> Option<String> {
    let lines: Vec<&str> = md.split_inclusive('\n').collect();
    let raw = *lines.get(line)?;
    let content = raw.trim_end_matches(['\n', '\r']);
    let ending = &raw[content.len()..];
    let item = open_items(md).into_iter().find(|i| i.line == line)?;
    if item.text != text {
        return None;
    }
    let ticked = match &item.reminder {
        Some(m) if m.repeat.is_some() => {
            let rule = m.repeat?;
            let first = m.due();
            let next = rule.next_after(first, now.max(first))?;
            let mut marker = if m.time.is_some() {
                format!("{REMINDER} {}", next.format(DUE_FORMAT))
            } else {
                format!("{REMINDER} {}", next.format("%Y-%m-%d"))
            };
            marker.push_str(&format!(" {REPEAT} {}", rule.text()));
            format!(
                "{}{marker}{}",
                &content[..m.range.start],
                &content[m.range.end..]
            )
        }
        _ => {
            let at = content.find("[ ]")?;
            format!("{}[x]{}", &content[..at], &content[at + 3..])
        }
    };
    let mut out = String::with_capacity(md.len() + 8);
    for (n, l) in lines.iter().enumerate() {
        if n == line {
            out.push_str(&ticked);
            out.push_str(ending);
        } else {
            out.push_str(l);
        }
    }
    Some(out)
}

/// The to-dos of each note as last read, by note id, with what they were
/// read from (its content hash, title and folder): see [`Library::todos_cached`].
pub type TodoCache = std::collections::HashMap<String, (String, Vec<Todo>)>;

impl Library {
    /// The open to-dos of every note (not locked, not in Recently Deleted),
    /// note by note in no special order.
    pub fn todos(&self) -> Result<Vec<Todo>> {
        self.todos_cached(&mut TodoCache::new())
    }

    /// [`Library::todos`], reading again only the notes that changed since
    /// `cache` was filled (the To-dos list is asked for after every change).
    pub fn todos_cached(&self, cache: &mut TodoCache) -> Result<Vec<Todo>> {
        let notes: Vec<NoteMeta> = self
            .metas()
            .filter(|m| m.flags & HAS_TODO != 0 && m.deleted.is_none() && !m.locked)
            .cloned()
            .collect();
        cache.retain(|id, _| notes.iter().any(|m| &m.id == id));
        let mut out = Vec::new();
        for m in notes {
            let key = format!("{}|{}|{}", m.hash, m.title, m.folder);
            if let Some((k, todos)) = cache.get(&m.id)
                && *k == key
            {
                out.extend(todos.iter().cloned());
                if out.len() >= MAX_TODOS {
                    out.truncate(MAX_TODOS);
                    return Ok(out);
                }
                continue;
            }
            let Ok(doc) = self.read(&m.id) else { continue };
            let mut mine = Vec::new();
            for item in open_items(&doc.body) {
                let reminder = item.reminder.as_ref();
                mine.push(Todo {
                    id: m.id.clone(),
                    title: m.title.clone(),
                    folder: m.folder.clone(),
                    line: item.line,
                    text: item.text,
                    due: reminder.map(|r| r.due().format(DUE_FORMAT).to_string()),
                    timed: reminder.is_some_and(|r| r.time.is_some()),
                    repeat: reminder
                        .and_then(|r| r.repeat)
                        .map(|r| r.text())
                        .unwrap_or_default(),
                });
            }
            out.extend(mine.iter().cloned());
            cache.insert(m.id.clone(), (key, mine));
            if out.len() >= MAX_TODOS {
                out.truncate(MAX_TODOS);
                return Ok(out);
            }
        }
        Ok(out)
    }

    /// Ticks the to-do on line `line` of note `id` (see [`tick`]) and saves
    /// the note. None when it changed in the meantime (nothing is saved).
    pub fn tick_todo(
        &mut self,
        id: &str,
        line: usize,
        text: &str,
        now: NaiveDateTime,
    ) -> Result<Option<NoteMeta>> {
        let doc = self.read(id)?;
        if doc.meta.locked || doc.meta.deleted.is_some() {
            return Ok(None);
        }
        match tick(&doc.body, line, text, now) {
            Some(body) => Ok(Some(self.save_body(id, &body)?)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn finds_open_items_with_their_reminders() {
        let md = "# Todo\n\n- [ ] Call the **dentist** ⏰ 2026-12-10 09:00\n- [x] Done\n  - [ ] Nested ⏱ 2026-01-01\n> 1. [ ] Quoted\n\n```\n- [ ] in code\n```\n\nNot - [ ] an item\n* [ ] Rent ⏰ 2026-12-05 🔁 every month\n";
        let got: Vec<(usize, String, Option<String>, bool)> = open_items(md)
            .into_iter()
            .map(|i| {
                (
                    i.line,
                    i.text,
                    i.reminder
                        .as_ref()
                        .map(|r| r.due().format(DUE_FORMAT).to_string()),
                    i.reminder.is_some_and(|r| r.repeat.is_some()),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    2,
                    "Call the dentist".into(),
                    Some("2026-12-10 09:00".into()),
                    false
                ),
                (4, "Nested".into(), None, false),
                (5, "Quoted".into(), None, false),
                (12, "Rent".into(), Some("2026-12-05 09:00".into()), true),
            ]
        );
    }

    #[test]
    fn ticks_items_and_moves_repeating_ones_on() {
        let md = "# T\r\n- [ ] Call ⏰ 2026-12-10 09:00\r\n- [ ] Rent ⏰ 2026-12-05 🔁 every month\r\n- [ ] Stretch ⏰ 2026-12-20 07:30 🔁 every day\r\n";
        let now = at("2026-12-09 14:05");
        assert_eq!(
            tick(md, 1, "Call", now).unwrap(),
            "# T\r\n- [x] Call ⏰ 2026-12-10 09:00\r\n- [ ] Rent ⏰ 2026-12-05 🔁 every month\r\n- [ ] Stretch ⏰ 2026-12-20 07:30 🔁 every day\r\n"
        );
        // Overdue: to the first time after now; no time written stays so.
        assert_eq!(
            tick(md, 2, "Rent", now).unwrap(),
            "# T\r\n- [ ] Call ⏰ 2026-12-10 09:00\r\n- [ ] Rent ⏰ 2027-01-05 🔁 every month\r\n- [ ] Stretch ⏰ 2026-12-20 07:30 🔁 every day\r\n"
        );
        // Still to come: the time after it.
        assert_eq!(
            tick(md, 3, "Stretch", now).unwrap(),
            "# T\r\n- [ ] Call ⏰ 2026-12-10 09:00\r\n- [ ] Rent ⏰ 2026-12-05 🔁 every month\r\n- [ ] Stretch ⏰ 2026-12-21 07:30 🔁 every day\r\n"
        );
        // Changed meanwhile: nothing.
        assert_eq!(tick(md, 1, "Call the bank", now), None);
        assert_eq!(tick(md, 0, "T", now), None);
        assert_eq!(tick(md, 9, "Call", now), None);
    }

    #[test]
    fn library_lists_and_ticks_todos() {
        let tmp = tempfile::tempdir().unwrap();
        let mut lib = Library::open_in_memory(tmp.path().join("notes")).unwrap();
        let a = lib
            .create("", "# Errands\n\n- [ ] Bins ⏰ 2026-12-10\n- [x] Old\n")
            .unwrap();
        lib.create("", "# Plain\n\nNo items\n").unwrap();
        let todos = lib.todos().unwrap();
        assert_eq!(todos.len(), 1);
        assert_eq!(
            (
                todos[0].text.as_str(),
                todos[0].due.as_deref(),
                todos[0].timed
            ),
            ("Bins", Some("2026-12-10 09:00"), false)
        );
        let saved = lib
            .tick_todo(&a.id, 2, "Bins", at("2026-12-09 10:00"))
            .unwrap()
            .unwrap();
        assert_eq!(saved.flags & HAS_TODO, 0);
        assert!(lib.todos().unwrap().is_empty());
        assert!(
            lib.tick_todo(&a.id, 2, "Bins", at("2026-12-09 10:00"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn the_cache_reads_again_only_what_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut lib = Library::open_in_memory(tmp.path().join("notes")).unwrap();
        let a = lib.create("", "# A\n\n- [ ] One\n").unwrap();
        lib.create("", "# B\n\n- [ ] Two\n").unwrap();
        let mut cache = TodoCache::new();
        let texts = |v: Vec<Todo>| {
            let mut t: Vec<String> = v.into_iter().map(|t| t.text).collect();
            t.sort();
            t
        };
        assert_eq!(texts(lib.todos_cached(&mut cache).unwrap()), ["One", "Two"]);
        assert_eq!(cache.len(), 2);
        lib.save_body(&a.id, "# A\n\n- [ ] One more\n").unwrap();
        assert_eq!(
            texts(lib.todos_cached(&mut cache).unwrap()),
            ["One more", "Two"]
        );
        lib.save_body(&a.id, "# A\n\n- [x] One more\n").unwrap();
        assert_eq!(texts(lib.todos_cached(&mut cache).unwrap()), ["Two"]);
        assert_eq!(cache.len(), 1, "notes without to-dos leave the cache");
    }
}
