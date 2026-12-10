//! The search index: a SQLite database in the app's data folder.
//!
//! It is only a cache. It can be deleted at any time and is rebuilt from the
//! notes folder. It stores note metadata (so the app starts instantly without
//! reading every file) and a full-text index (FTS5, trigram tokenizer) over
//! case- and accent-folded text, so partial words match.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::Result;
use crate::csvtext::LinkedTable;
use crate::fold::{fold, fold_with_map};
use crate::library::NoteMeta;
use crate::links::{self, Backlink, NoteLinks, OutgoingLink, TagCount};
use crate::reminders::{NoteReminder, Reminder};

// 3: note links and tags (note_tags, note_links).
// 5: text of linked CSV/TSV files in `body` (note_tables). A new version wipes
//    the index, so existing notes are indexed again once.
// 6: reminders (note_reminders), and the has:reminder flag.
// 7: titles, previews and search text decode "&#32;"-style character references.
// 8: picture sizes (`![Cat|300](…)`) are left out of titles, previews and search text.
// 9: countdowns and repeating reminders in note_reminders (kind, rpt, todo).
const SCHEMA_VERSION: &str = "9";

pub struct Index {
    conn: Connection,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub id: String,
    /// True when every search term appears in the title.
    pub title_match: bool,
    /// A short piece of body text around the first match (for the note list).
    pub snippet: Option<String>,
}

impl Index {
    /// Opens (or creates) the index for the notes folder identified by `root_key`.
    /// An index built for a different folder, or by an older schema, is wiped.
    pub fn open(path: &Path, root_key: &str) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = match Connection::open(path) {
            Ok(c) => c,
            Err(_) => {
                // A corrupt cache is simply rebuilt.
                let _ = std::fs::remove_file(path);
                Connection::open(path)?
            }
        };
        Self::init(conn, root_key)
    }

    pub fn open_in_memory(root_key: &str) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, root_key)
    }

    /// Empties the journal (WAL) into the database, e.g. after a note was
    /// locked, so its old text isn't left in the journal (in the database
    /// it was zeroed: secure_delete). Best effort.
    pub fn checkpoint(&self) {
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }

    fn init(conn: Connection, root_key: &str) -> Result<Self> {
        // secure_delete: text removed from the index (a note that got locked)
        // is overwritten with zeros, not left readable in free space.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA secure_delete=ON;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-32768;
             PRAGMA mmap_size=268435456;
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        let get = |k: &str| -> Result<Option<String>> {
            Ok(conn
                .query_row("SELECT value FROM meta WHERE key=?1", [k], |r| r.get(0))
                .optional()?)
        };
        let same = get("schema")?.as_deref() == Some(SCHEMA_VERSION)
            && get("root")?.as_deref() == Some(root_key);
        if !same {
            conn.execute_batch(
                "DROP TABLE IF EXISTS notes_fts;
                 DROP TABLE IF EXISTS notes;
                 DROP TABLE IF EXISTS folders;
                 DROP TABLE IF EXISTS note_tags;
                 DROP TABLE IF EXISTS note_links;
                 DROP TABLE IF EXISTS note_tables;
                 DROP TABLE IF EXISTS note_reminders;",
            )?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS notes(
                rowid INTEGER PRIMARY KEY,
                id TEXT NOT NULL UNIQUE,
                path TEXT NOT NULL,
                folder TEXT NOT NULL,
                title TEXT NOT NULL,
                preview TEXT NOT NULL,
                created INTEGER NOT NULL,
                updated INTEGER NOT NULL,
                pinned INTEGER NOT NULL,
                deleted INTEGER,
                math INTEGER,
                locked INTEGER NOT NULL DEFAULT 0,
                flags INTEGER NOT NULL DEFAULT 0,
                mtime INTEGER NOT NULL,
                size INTEGER NOT NULL,
                hash TEXT NOT NULL,
                body TEXT NOT NULL,
                title_f TEXT NOT NULL,
                body_f TEXT NOT NULL
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(
                title_f, body_f, content='notes', content_rowid='rowid', tokenize='trigram'
             );
             CREATE TRIGGER IF NOT EXISTS notes_ai AFTER INSERT ON notes BEGIN
                INSERT INTO notes_fts(rowid, title_f, body_f) VALUES (new.rowid, new.title_f, new.body_f);
             END;
             CREATE TRIGGER IF NOT EXISTS notes_ad AFTER DELETE ON notes BEGIN
                INSERT INTO notes_fts(notes_fts, rowid, title_f, body_f) VALUES ('delete', old.rowid, old.title_f, old.body_f);
             END;
             CREATE TRIGGER IF NOT EXISTS notes_au AFTER UPDATE ON notes BEGIN
                INSERT INTO notes_fts(notes_fts, rowid, title_f, body_f) VALUES ('delete', old.rowid, old.title_f, old.body_f);
                INSERT INTO notes_fts(rowid, title_f, body_f) VALUES (new.rowid, new.title_f, new.body_f);
             END;
             CREATE TABLE IF NOT EXISTS folders(path TEXT PRIMARY KEY);
             -- Links and tags (see crate::links). `note` is notes.rowid; parents
             -- of nested tags get their own rows (work/meetings also adds work).
             CREATE TABLE IF NOT EXISTS note_tags(
                note INTEGER NOT NULL,
                tag TEXT NOT NULL,
                name TEXT NOT NULL,
                PRIMARY KEY(note, tag)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS note_tags_tag ON note_tags(tag, name);
             CREATE TABLE IF NOT EXISTS note_links(
                note INTEGER NOT NULL,
                target TEXT NOT NULL,
                name TEXT NOT NULL,
                snippet TEXT NOT NULL,
                pos INTEGER NOT NULL,
                PRIMARY KEY(note, target)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS note_links_target ON note_links(target);
             CREATE INDEX IF NOT EXISTS notes_title_f ON notes(title_f);
             -- CSV/TSV files a note links (see crate::csvtext): `file` is the
             -- path in the notes folder, `found` whether it was there when the
             -- note was indexed (so that its text is in notes.body).
             CREATE TABLE IF NOT EXISTS note_tables(
                note INTEGER NOT NULL,
                file TEXT NOT NULL,
                found INTEGER NOT NULL,
                PRIMARY KEY(note, file)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS note_tables_file ON note_tables(file);
             CREATE TRIGGER IF NOT EXISTS notes_links_ad AFTER DELETE ON notes BEGIN
                DELETE FROM note_tags WHERE note = old.rowid;
                DELETE FROM note_links WHERE note = old.rowid;
                DELETE FROM note_tables WHERE note = old.rowid;
             END;
             -- Reminders and countdowns (kind 1; see crate::reminders), in
             -- order (`pos`). `due` is the local time as written (\"2026-12-01
             -- 09:00\", sorts by time); a repeating one's (`rpt`, \"every
             -- week\") is its first time. `todo`: on a checklist line.
             -- Notes in Recently Deleted and locked notes have none.
             CREATE TABLE IF NOT EXISTS note_reminders(
                note INTEGER NOT NULL,
                pos INTEGER NOT NULL,
                due TEXT NOT NULL,
                timed INTEGER NOT NULL,
                done INTEGER NOT NULL,
                text TEXT NOT NULL,
                kind INTEGER NOT NULL,
                rpt TEXT NOT NULL,
                todo INTEGER NOT NULL,
                PRIMARY KEY(note, pos)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS note_reminders_due ON note_reminders(done, due);
             CREATE TRIGGER IF NOT EXISTS notes_reminders_ad AFTER DELETE ON notes BEGIN
                DELETE FROM note_reminders WHERE note = old.rowid;
             END;",
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('schema', ?1), ('root', ?2)",
            params![SCHEMA_VERSION, root_key],
        )?;
        Ok(Self { conn })
    }

    pub fn begin(&self) -> Result<()> {
        self.conn.execute_batch("BEGIN")?;
        Ok(())
    }

    pub fn commit(&self) -> Result<()> {
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }

    /// Loads all note metadata and folders (used at startup).
    pub fn load(&self) -> Result<(Vec<NoteMeta>, Vec<String>)> {
        let mut stmt = self.conn.prepare(
            "SELECT id, path, folder, title, preview, created, updated, pinned, deleted, math, mtime, size, hash, locked, flags FROM notes",
        )?;
        let notes = stmt
            .query_map([], |r| {
                Ok(NoteMeta {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    folder: r.get(2)?,
                    title: r.get(3)?,
                    preview: r.get(4)?,
                    created: r.get(5)?,
                    updated: r.get(6)?,
                    pinned: r.get::<_, i64>(7)? != 0,
                    deleted: r.get(8)?,
                    math: r.get::<_, Option<i64>>(9)?.map(|m| m != 0),
                    mtime: r.get(10)?,
                    size: r.get::<_, i64>(11)? as u64,
                    hash: r.get(12)?,
                    locked: r.get::<_, i64>(13)? != 0,
                    flags: r.get::<_, i64>(14)? as u8,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM folders ORDER BY path")?;
        let folders = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok((notes, folders))
    }

    /// Inserts or updates one note. `plain` is the body as plain text (plus
    /// the rows of the tables it links, see [`Index::set_tables`]).
    pub fn upsert(&self, m: &NoteMeta, plain: &str) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO notes(id, path, folder, title, preview, created, updated, pinned, deleted, math, mtime, size, hash, body, title_f, body_f, locked, flags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
             ON CONFLICT(id) DO UPDATE SET
                path=excluded.path, folder=excluded.folder, title=excluded.title, preview=excluded.preview,
                created=excluded.created, updated=excluded.updated, pinned=excluded.pinned,
                deleted=excluded.deleted, math=excluded.math, mtime=excluded.mtime, size=excluded.size,
                hash=excluded.hash, body=excluded.body, title_f=excluded.title_f, body_f=excluded.body_f,
                locked=excluded.locked, flags=excluded.flags",
        )?;
        stmt.execute(params![
            m.id,
            m.path,
            m.folder,
            m.title,
            m.preview,
            m.created,
            m.updated,
            m.pinned as i64,
            m.deleted,
            m.math.map(|b| b as i64),
            m.mtime,
            m.size as i64,
            m.hash,
            plain,
            fold(&m.title),
            fold(plain),
            m.locked as i64,
            m.flags as i64,
        ])?;
        Ok(())
    }

    /// Updates only the metadata columns (path, pin, folder, …) when the text didn't change.
    pub fn update_meta(&self, m: &NoteMeta) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "UPDATE notes SET path=?2, folder=?3, created=?4, updated=?5, pinned=?6, deleted=?7, math=?8, mtime=?9, size=?10, hash=?11, locked=?12
             WHERE id=?1",
        )?;
        stmt.execute(params![
            m.id,
            m.path,
            m.folder,
            m.created,
            m.updated,
            m.pinned as i64,
            m.deleted,
            m.math.map(|b| b as i64),
            m.mtime,
            m.size as i64,
            m.hash,
            m.locked as i64,
        ])?;
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM notes WHERE id=?1")?
            .execute([id])?;
        Ok(())
    }

    pub fn set_folders(&self, folders: &[String]) -> Result<()> {
        self.conn.execute("DELETE FROM folders", [])?;
        let mut stmt = self
            .conn
            .prepare_cached("INSERT OR IGNORE INTO folders(path) VALUES (?1)")?;
        for f in folders {
            stmt.execute([f])?;
        }
        Ok(())
    }

    /// Searches titles and bodies. Every term must match (case- and
    /// accent-insensitive, partial words). Results: title matches first, then
    /// most recently edited. Snippets are computed for the first `snippets` hits.
    pub fn search(&self, query: &str, limit: usize, snippets: usize) -> Result<Vec<SearchHit>> {
        let folded = fold(query);
        let terms: Vec<&str> = folded.split_whitespace().take(8).collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let long: Vec<&str> = terms
            .iter()
            .copied()
            .filter(|t| t.chars().count() >= 3)
            .collect();
        let short: Vec<&str> = terms
            .iter()
            .copied()
            .filter(|t| t.chars().count() < 3)
            .collect();

        let mut args: Vec<String> = Vec::new();
        let mut conds: Vec<String> = Vec::new();
        if !long.is_empty() {
            let fts_query = long
                .iter()
                .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(" ");
            args.push(fts_query);
            conds.push(format!(
                "n.rowid IN (SELECT rowid FROM notes_fts WHERE notes_fts MATCH ?{})",
                args.len()
            ));
        }
        for t in &short {
            args.push(format!("%{}%", escape_like(t)));
            let i = args.len();
            conds.push(format!(
                "(n.title_f LIKE ?{i} ESCAPE '\\' OR n.body_f LIKE ?{i} ESCAPE '\\')"
            ));
        }
        // Title matches first, then most recent.
        let title_cond = terms
            .iter()
            .map(|t| {
                args.push((*t).to_string());
                format!("instr(n.title_f, ?{}) > 0", args.len())
            })
            .collect::<Vec<_>>()
            .join(" AND ");
        let sql = format!(
            "SELECT n.rowid, n.id, ({title_cond}) AS tm FROM notes n WHERE {} ORDER BY tm DESC, n.updated DESC LIMIT {limit}",
            conds.join(" AND ")
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })?;
        let mut hits = Vec::new();
        let mut body_stmt = self
            .conn
            .prepare_cached("SELECT body, body_f FROM notes WHERE rowid=?1")?;
        for (i, row) in rows.enumerate() {
            let (rowid, id, title_match) = row?;
            // Only the first results need a snippet (the list shows previews otherwise).
            let snippet = if i < snippets {
                let (body, folded): (String, String) =
                    body_stmt.query_row([rowid], |r| Ok((r.get(0)?, r.get(1)?)))?;
                make_snippet(&body, &folded, &terms)
            } else {
                None
            };
            hits.push(SearchHit {
                id,
                title_match,
                snippet,
            });
        }
        Ok(hits)
    }

    /// Number of indexed notes (for diagnostics).
    pub fn count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))?)
    }

    /// Replaces the CSV/TSV files stored for note `id` (call after
    /// [`Index::upsert`], with the files whose text went into it).
    pub fn set_tables(&self, id: &str, tables: &[LinkedTable]) -> Result<()> {
        self.conn
            .prepare_cached(
                "DELETE FROM note_tables WHERE note = (SELECT rowid FROM notes WHERE id = ?1)",
            )?
            .execute([id])?;
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO note_tables(note, file, found)
             SELECT rowid, ?2, ?3 FROM notes WHERE id = ?1",
        )?;
        for t in tables {
            stmt.execute(params![id, t.path, t.found as i64])?;
        }
        Ok(())
    }

    /// Linked CSV/TSV files that weren't there when their notes were indexed.
    pub fn missing_tables(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT DISTINCT file FROM note_tables WHERE found = 0")?;
        let files = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(files)
    }

    /// Notes linking any of `files` (paths in the notes folder).
    pub fn notes_linking_tables(&self, files: &[String]) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.id FROM note_tables t JOIN notes n ON n.rowid = t.note WHERE t.file = ?1",
        )?;
        let mut ids = std::collections::BTreeSet::new();
        for f in files {
            for id in stmt.query_map([f], |r| r.get::<_, String>(0))? {
                ids.insert(id?);
            }
        }
        Ok(ids.into_iter().collect())
    }
}

// ---------------------------------------------------------------------------
// Links and tags (see crate::links). Only notes outside Recently Deleted have
// rows: moving a note to or from the trash always rewrites it (write_note ->
// set_links), so tags() can count rows without looking at the notes table.
// ---------------------------------------------------------------------------

impl Index {
    /// Replaces the tags and link targets stored for note `m` (call after
    /// [`Index::upsert`], also when only `deleted` changed). Notes in Recently
    /// Deleted get none.
    pub fn set_links(&self, m: &NoteMeta, found: &NoteLinks) -> Result<()> {
        let rowid: Option<i64> = self
            .conn
            .prepare_cached("SELECT rowid FROM notes WHERE id=?1")?
            .query_row([&m.id], |r| r.get(0))
            .optional()?;
        let Some(rowid) = rowid else {
            return Ok(());
        };
        self.conn
            .prepare_cached("DELETE FROM note_tags WHERE note=?1")?
            .execute([rowid])?;
        self.conn
            .prepare_cached("DELETE FROM note_links WHERE note=?1")?
            .execute([rowid])?;
        if m.deleted.is_some() {
            return Ok(());
        }
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO note_tags(note, tag, name) VALUES (?1, ?2, ?3)",
        )?;
        for t in links::with_parents(&found.tags) {
            stmt.execute(params![rowid, t.key, t.name])?;
        }
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO note_links(note, target, name, snippet, pos) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (pos, l) in found.links.iter().enumerate() {
            stmt.execute(params![rowid, l.key, l.target, l.snippet, pos as i64])?;
        }
        Ok(())
    }

    /// Every tag (nested ones also counted under their parents), ordered like
    /// a tree: "work", "work/meetings", "work-x". The display name is the
    /// spelling most notes use.
    pub fn tags(&self) -> Result<Vec<TagCount>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT tag, name, count(*) FROM note_tags GROUP BY tag, name")?;
        // key -> (count, best name, notes using the best name)
        let mut by_key: std::collections::HashMap<String, (usize, String, usize)> =
            std::collections::HashMap::new();
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as usize,
            ))
        })?;
        for row in rows {
            let (key, name, n) = row?;
            let e = by_key.entry(key).or_insert((0, String::new(), 0));
            e.0 += n;
            if n > e.2 || (n == e.2 && name < e.1) {
                e.1 = name;
                e.2 = n;
            }
        }
        let mut out: Vec<(String, TagCount)> = by_key
            .into_iter()
            .map(|(key, (count, tag, _))| (key, TagCount { tag, count }))
            .collect();
        out.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
        Ok(out.into_iter().map(|(_, t)| t).collect())
    }

    /// Notes tagged with `key` ([`links::tag_key`]) or a tag nested under it, most recent first.
    pub fn notes_with_tag(&self, key: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.id FROM note_tags t JOIN notes n ON n.rowid = t.note
             WHERE t.tag = ?1 AND n.deleted IS NULL ORDER BY n.updated DESC, n.id",
        )?;
        let ids = stmt
            .query_map([key], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(ids)
    }

    /// The note a link with title `key` ([`links::title_key`]) opens: the most
    /// recently edited note with that title.
    pub fn resolve_title(&self, key: &str) -> Result<Option<String>> {
        if key.is_empty() {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id FROM notes WHERE title_f = ?1 AND deleted IS NULL
                 ORDER BY updated DESC, id DESC LIMIT 1",
            )?
            .query_row([key], |r| r.get(0))
            .optional()?)
    }

    /// Notes (not in Recently Deleted) with a link to the title `key`.
    pub fn linking_to(&self, key: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.id FROM note_links l JOIN notes n ON n.rowid = l.note
             WHERE l.target = ?1 AND n.deleted IS NULL ORDER BY n.id",
        )?;
        let ids = stmt
            .query_map([key], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(ids)
    }

    /// Notes whose links open note `id`, most recent first (see [`Index::resolve_title`]).
    pub fn backlinks(&self, id: &str) -> Result<Vec<Backlink>> {
        let key: Option<String> = self
            .conn
            .prepare_cached("SELECT title_f FROM notes WHERE id = ?1 AND deleted IS NULL")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        let Some(key) = key else {
            return Ok(Vec::new());
        };
        // Another note with the same title, edited more recently, gets the links.
        if self.resolve_title(&key)?.as_deref() != Some(id) {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.id, n.title, n.folder, l.snippet FROM note_links l JOIN notes n ON n.rowid = l.note
             WHERE l.target = ?1 AND n.deleted IS NULL AND n.id <> ?2 ORDER BY n.updated DESC, n.id",
        )?;
        let out = stmt
            .query_map(params![key, id], |r| {
                Ok(Backlink {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    folder: r.get(2)?,
                    snippet: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(out)
    }

    /// The links in note `id`, in order, with the notes they open.
    pub fn outgoing_links(&self, id: &str) -> Result<Vec<OutgoingLink>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT l.name, (SELECT r.id FROM notes r WHERE r.title_f = l.target AND r.deleted IS NULL
                             ORDER BY r.updated DESC, r.id DESC LIMIT 1)
             FROM note_links l JOIN notes n ON n.rowid = l.note WHERE n.id = ?1 ORDER BY l.pos",
        )?;
        let out = stmt
            .query_map([id], |r| {
                Ok(OutgoingLink {
                    target: r.get(0)?,
                    id: r.get(1)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Reminders (see crate::reminders).
// ---------------------------------------------------------------------------

impl Index {
    /// Replaces the reminders stored for note `m` (call after [`Index::upsert`],
    /// also when only `deleted` changed). Notes in Recently Deleted and locked
    /// notes get none. Returns whether they changed.
    pub fn set_reminders(&self, m: &NoteMeta, found: &[NoteReminder]) -> Result<bool> {
        let rowid: Option<i64> = self
            .conn
            .prepare_cached("SELECT rowid FROM notes WHERE id=?1")?
            .query_row([&m.id], |r| r.get(0))
            .optional()?;
        let Some(rowid) = rowid else {
            return Ok(false);
        };
        let rows: &[NoteReminder] = if m.deleted.is_some() || m.locked {
            &[]
        } else {
            found
        };
        let before = self
            .conn
            .prepare_cached(
                "SELECT due, timed, text, done, kind, rpt, todo FROM note_reminders WHERE note=?1 ORDER BY pos",
            )?
            .query_map([rowid], |r| {
                Ok(NoteReminder {
                    due: r.get(0)?,
                    timed: r.get::<_, i64>(1)? != 0,
                    text: r.get(2)?,
                    done: r.get::<_, i64>(3)? != 0,
                    countdown: r.get::<_, i64>(4)? != 0,
                    repeat: r.get(5)?,
                    todo: r.get::<_, i64>(6)? != 0,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if before == rows {
            return Ok(false);
        }
        self.conn
            .prepare_cached("DELETE FROM note_reminders WHERE note=?1")?
            .execute([rowid])?;
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO note_reminders(note, pos, due, timed, done, text, kind, rpt, todo)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (pos, r) in rows.iter().enumerate() {
            stmt.execute(params![
                rowid,
                pos as i64,
                r.due,
                r.timed as i64,
                r.done as i64,
                r.text,
                r.countdown as i64,
                r.repeat,
                r.todo as i64
            ])?;
        }
        Ok(true)
    }

    /// Reminders (and with `countdowns`, countdowns) not ticked off, soonest
    /// first; with `range`, only those due from `range.0` to `range.1` (both
    /// included, as written in the index). Repeating ones that aren't to-dos
    /// come with their first time, when that's up to `range.1`: their times
    /// are the caller's business (crate::reminders::with_times).
    pub fn reminders(
        &self,
        range: Option<(String, String)>,
        countdowns: bool,
    ) -> Result<Vec<Reminder>> {
        let (from, to) = range.unwrap_or_else(|| (String::new(), "~".into()));
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.id, n.title, n.folder, r.due, r.timed, r.text, r.done, n.updated, r.kind, r.rpt, r.todo
             FROM note_reminders r JOIN notes n ON n.rowid = r.note
             WHERE r.done = 0 AND n.deleted IS NULL AND (r.kind = 0 OR ?3)
               AND r.due <= ?2 AND (r.due >= ?1 OR (r.rpt <> '' AND r.todo = 0))
             ORDER BY r.due, n.id, r.pos",
        )?;
        let out = stmt
            .query_map(params![from, to, countdowns], reminder_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(out)
    }

    /// Repeating reminders not ticked off that aren't to-dos (with their first time).
    pub fn repeating_reminders(&self) -> Result<Vec<Reminder>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.id, n.title, n.folder, r.due, r.timed, r.text, r.done, n.updated, r.kind, r.rpt, r.todo
             FROM note_reminders r JOIN notes n ON n.rowid = r.note
             WHERE r.done = 0 AND n.deleted IS NULL AND r.rpt <> '' AND r.todo = 0",
        )?;
        let out = stmt
            .query_map([], reminder_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(out)
    }

    /// The due time of the next reminder (and with `countdowns`, countdown)
    /// not ticked off, after `after` (as written in the index), repeating ones
    /// left out (see [`Index::repeating_reminders`]).
    pub fn next_reminder_after(&self, after: &str, countdowns: bool) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT min(r.due) FROM note_reminders r JOIN notes n ON n.rowid = r.note
                 WHERE r.done = 0 AND r.due > ?1 AND n.deleted IS NULL AND (r.kind = 0 OR ?2)
                   AND (r.rpt = '' OR r.todo = 1)",
            )?
            .query_row(params![after, countdowns], |r| r.get(0))?)
    }
}

/// A row of the reminder queries above.
fn reminder_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder {
        id: r.get(0)?,
        title: r.get(1)?,
        folder: r.get(2)?,
        due: r.get(3)?,
        timed: r.get::<_, i64>(4)? != 0,
        text: r.get(5)?,
        done: r.get::<_, i64>(6)? != 0,
        edited: crate::reminders::local_time(r.get(7)?),
        countdown: r.get::<_, i64>(8)? != 0,
        repeat: r.get(9)?,
        todo: r.get::<_, i64>(10)? != 0,
    })
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Picks the body line containing the first match and trims it around the match.
/// `body_f` is `fold(body)`, which has the same lines: lines without a match
/// are skipped there without folding them again (bodies with linked tables
/// can have many thousands of lines).
fn make_snippet(body: &str, body_f: &str, terms: &[&str]) -> Option<String> {
    // The first line is the title, which the list already shows.
    for (line, line_f) in body.lines().zip(body_f.lines()).skip(1) {
        if !terms.iter().any(|t| line_f.contains(t)) {
            continue;
        }
        let (folded, map) = fold_with_map(line);
        let Some(pos) = terms.iter().filter_map(|t| folded.find(t)).min() else {
            continue;
        };
        let start_byte = map[pos];
        // Show some context before the match, cut at a char boundary.
        let before: Vec<(usize, char)> = line[..start_byte].char_indices().collect();
        let ctx_start = if before.len() > 30 {
            before[before.len() - 30].0
        } else {
            0
        };
        let mut s = String::new();
        if ctx_start > 0 {
            s.push('…');
        }
        let rest = &line[ctx_start..];
        match rest.char_indices().nth(140) {
            Some((idx, _)) => {
                s.push_str(&rest[..idx]);
                s.push('…');
            }
            None => s.push_str(rest),
        }
        return Some(s);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, title: &str, updated: i64) -> NoteMeta {
        NoteMeta {
            id: id.into(),
            path: format!("{title}.md"),
            folder: String::new(),
            title: title.into(),
            preview: String::new(),
            created: 0,
            updated,
            pinned: false,
            deleted: None,
            math: None,
            locked: false,
            flags: 0,
            mtime: 0,
            size: 0,
            hash: String::new(),
        }
    }

    #[test]
    fn search_ranks_title_matches_first_then_recent() {
        let idx = Index::open_in_memory("x").unwrap();
        idx.upsert(&meta("a", "Groceries", 1), "Groceries\nmilk eggs")
            .unwrap();
        idx.upsert(
            &meta("b", "Weekend", 3),
            "Weekend\nbuy groceries and coffee",
        )
        .unwrap();
        idx.upsert(&meta("c", "Café ideas", 2), "Café ideas\nespresso")
            .unwrap();
        idx.upsert(&meta("d", "Old groceries", 0), "Old groceries\n")
            .unwrap();

        let ids = |q: &str| -> Vec<String> {
            idx.search(q, 100, 10)
                .unwrap()
                .into_iter()
                .map(|h| h.id)
                .collect()
        };
        assert_eq!(ids("grocer"), vec!["a", "d", "b"]);
        assert_eq!(ids("CAFE"), vec!["c"]); // accent + case insensitive
        assert_eq!(ids("coffee"), vec!["b"]);
        assert_eq!(ids("gro cof"), vec!["b"]); // all terms must match; short term uses LIKE
        assert_eq!(ids("zzz"), Vec::<String>::new());
        assert_eq!(ids("  "), Vec::<String>::new());
        assert_eq!(ids("\"quoted"), Vec::<String>::new()); // no SQL/FTS syntax errors
        assert_eq!(ids("50%"), Vec::<String>::new());
    }

    #[test]
    fn snippet_shows_match_context() {
        let idx = Index::open_in_memory("x").unwrap();
        idx.upsert(
            &meta("a", "Trip", 1),
            "Trip\nfirst line\nWe should visit the Musée d'Orsay on Sunday",
        )
        .unwrap();
        let hits = idx.search("musee", 10, 10).unwrap();
        assert_eq!(
            hits[0].snippet.as_deref(),
            Some("We should visit the Musée d'Orsay on Sunday")
        );
        assert!(!hits[0].title_match);
    }

    #[test]
    fn snippet_from_deep_in_a_long_body() {
        // Like a note with a linked table: thousands of lines after the text.
        let idx = Index::open_in_memory("x").unwrap();
        let mut plain = String::from("Sales\nİstanbul office\n");
        for i in 0..3000 {
            plain.push_str(&format!("Row {i} · Ærø · {}\n", i * 3));
        }
        plain.push_str("Zoë Šmidt · Crème · 42\n");
        idx.upsert(&meta("a", "Sales", 1), &plain).unwrap();
        let hits = idx.search("smidt creme", 10, 10).unwrap();
        assert_eq!(hits[0].snippet.as_deref(), Some("Zoë Šmidt · Crème · 42"));
        let hits = idx.search("istanbul", 10, 10).unwrap();
        assert_eq!(hits[0].snippet.as_deref(), Some("İstanbul office"));
    }

    #[test]
    fn update_and_remove_keep_fts_in_sync() {
        let idx = Index::open_in_memory("x").unwrap();
        idx.upsert(&meta("a", "Alpha", 1), "Alpha\nbanana").unwrap();
        idx.upsert(&meta("a", "Alpha", 2), "Alpha\ncherry").unwrap();
        assert!(idx.search("banana", 10, 0).unwrap().is_empty());
        assert_eq!(idx.search("cherry", 10, 0).unwrap().len(), 1);
        idx.remove("a").unwrap();
        assert!(idx.search("cherry", 10, 0).unwrap().is_empty());
        assert_eq!(idx.count().unwrap(), 0);
    }
}
