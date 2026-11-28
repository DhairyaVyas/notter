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
use crate::fold::{fold, fold_with_map};
use crate::library::NoteMeta;

const SCHEMA_VERSION: &str = "2";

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

    fn init(conn: Connection, root_key: &str) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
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
                 DROP TABLE IF EXISTS folders;",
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
             CREATE TABLE IF NOT EXISTS folders(path TEXT PRIMARY KEY);",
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
            "SELECT id, path, folder, title, preview, created, updated, pinned, deleted, math, mtime, size, hash, locked FROM notes",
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

    /// Inserts or updates one note. `plain` is the body as plain text.
    pub fn upsert(&self, m: &NoteMeta, plain: &str) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO notes(id, path, folder, title, preview, created, updated, pinned, deleted, math, mtime, size, hash, body, title_f, body_f, locked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(id) DO UPDATE SET
                path=excluded.path, folder=excluded.folder, title=excluded.title, preview=excluded.preview,
                created=excluded.created, updated=excluded.updated, pinned=excluded.pinned,
                deleted=excluded.deleted, math=excluded.math, mtime=excluded.mtime, size=excluded.size,
                hash=excluded.hash, body=excluded.body, title_f=excluded.title_f, body_f=excluded.body_f,
                locked=excluded.locked",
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
            .prepare_cached("SELECT body FROM notes WHERE rowid=?1")?;
        for (i, row) in rows.enumerate() {
            let (rowid, id, title_match) = row?;
            // Only the first results need a snippet (the list shows previews otherwise).
            let snippet = if i < snippets {
                let body: String = body_stmt.query_row([rowid], |r| r.get(0))?;
                make_snippet(&body, &terms)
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
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Picks the body line containing the first match and trims it around the match.
fn make_snippet(body: &str, terms: &[&str]) -> Option<String> {
    // The first line is the title, which the list already shows.
    for line in body.lines().skip(1) {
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
