//! Version history: earlier versions of every note, so a note can be put back
//! the way it was after a bad edit, a sync merge, another program or an AI app
//! changed it, or after it was deleted permanently.
//!
//! # Storage
//!
//! Outside the notes folder, in the app's data folder: one SQLite database per
//! notes folder, `<app data>/history/<16-hex hash of the notes folder path>.sqlite`
//! ([`HistoryStore::file_for`]). A version is the note's whole file text (front
//! matter + body), so locked notes stay encrypted in history. Text is stored
//! as is: notes are small and Markdown compresses poorly at that size (deflate
//! keeps ~85% of a 500-byte note, ~75% of 2 KB, ~65% of 8 KB), so compression
//! isn't worth a second storage format. A database rather than a file per
//! version: listing needs titles (one query instead of opening every file),
//! the rolling "edit" version below is rewritten on every autosave (a row
//! update instead of a new file each time), tiny files waste a disk cluster
//! each and are slow on Windows (virus scanner), and the app and the AI
//! add-on can write at the same time safely (WAL + busy timeout).
//!
//! # When versions are saved
//!
//! Every version has a [`Reason`]. Nothing is ever stored twice in a row: a
//! version identical to the newest one is skipped.
//!
//! * **Edits** ([`Reason::Edit`], from the app; [`Reason::Ai`], from the AI
//!   add-on): the newest version follows the text as it is saved. An editing
//!   period starts with the first save after something else happened (or
//!   after [`EDIT_WINDOW`]); during it, each save updates that one version in
//!   place, so the newest version is always the latest text, and there is
//!   one version per 10 minutes of editing. If the text being replaced isn't
//!   in history yet (the note was never edited here, or another program
//!   changed it), it is saved first.
//! * **Other programs** ([`Reason::External`], app only): when a scan finds
//!   that a file changed, the new text is saved (rolling the same way, so a
//!   program saving every few seconds makes one version per 10 minutes).
//!   The text it replaced is only there if Notter had saved it: history holds
//!   the last version Notter saw, not edits it never saw.
//! * **Before sync changes a note** ([`Reason::Sync`]), **before restoring a
//!   version** ([`Reason::Restore`]) and **before deleting permanently**
//!   ([`Reason::Delete`]): the current text is saved (unless it already is
//!   the newest version). Deleted notes are remembered ([`HistoryStore::gone_notes`]).
//!
//! Locked notes: their versions are encrypted text. When a note becomes
//! locked, its versions from before (plain text) are deleted, so locking a
//! note leaves no readable copy behind.
//!
//! # Retention
//!
//! Thinned whenever a version is added ([`keep_flags`]): everything from the
//! last 24 hours, then one per hour for 7 days, one per day for 90 days,
//! nothing older, but always the 5 most recent, and at most 200 per note.
//! Versions of deleted notes are kept for 90 days after the deletion.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde::Serialize;

use crate::library::{
    Library, NoteMeta, clean_folder, content_hash, depth, dir_of, now_secs_ms,
    rewrite_attachment_links, short_hash,
};
use crate::lock::{self, KeyInfo, KeySource};
use crate::note::{self, Millis};
use crate::{Error, Result, TRASH_DIR};

const MINUTE: Millis = 60 * 1000;
const HOUR: Millis = 60 * MINUTE;
const DAY: Millis = 24 * HOUR;

/// Saves within this time of the start of an editing period update its version.
pub const EDIT_WINDOW: Millis = 10 * MINUTE;
/// Every version younger than this is kept.
pub const KEEP_ALL: Millis = DAY;
/// Then one per hour up to this age...
pub const KEEP_HOURLY: Millis = 7 * DAY;
/// ...then one per day up to this age; older ones are deleted.
pub const KEEP_DAILY: Millis = 90 * DAY;
/// The most recent versions of a note are always kept, however old.
pub const KEEP_MIN: usize = 5;
/// At most this many versions per note.
pub const MAX_VERSIONS: usize = 200;
/// At most this much text (bytes) in one note's versions; the oldest go first.
/// Five versions of the biggest possible note (10 MB) fit, while notes of an
/// ordinary size (a few KB) reach [`MAX_VERSIONS`] long before this. Without
/// it, a big note edited often could fill the disk (200 × 10 MB = 2 GB).
pub const MAX_NOTE_HISTORY_BYTES: u64 = 50 * 1024 * 1024;
/// Versions of a deleted note are kept this long after it was deleted.
pub const KEEP_DELETED: Millis = 90 * DAY;

const SCHEMA_VERSION: i64 = 1;

/// Why a version was saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Edited in the app: the latest text of an editing period (or the text
    /// from just before it started).
    Edit,
    /// Edited by an AI app through the notter-mcp add-on (same rules as `Edit`).
    Ai,
    /// Changed by another program: the text Notter found.
    External,
    /// The text from just before sync changed the note.
    Sync,
    /// The text from just before an older version was restored.
    Restore,
    /// The text from just before the note was deleted permanently.
    Delete,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Edit => "edit",
            Reason::Ai => "ai",
            Reason::External => "external",
            Reason::Sync => "sync",
            Reason::Restore => "restore",
            Reason::Delete => "delete",
        }
    }

    pub fn parse(s: &str) -> Option<Reason> {
        Some(match s {
            "edit" => Reason::Edit,
            "ai" => Reason::Ai,
            "external" => Reason::External,
            "sync" => Reason::Sync,
            "restore" => Reason::Restore,
            "delete" => Reason::Delete,
            _ => return None,
        })
    }
}

/// Who writes through the library that owns the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// The app: saves are [`Reason::Edit`], and scans record changes made by
    /// other programs ([`Reason::External`]).
    App,
    /// The AI add-on: saves are [`Reason::Ai`]. Its scans record nothing (it
    /// sees the app's own saves as changes on disk).
    Ai,
}

/// One saved version (without its text), newest first in [`HistoryStore::list`].
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// When it was saved (ms since the epoch). Identifies the version within its note.
    pub ts: Millis,
    /// Size of the file text in bytes.
    pub size: u64,
    pub reason: Reason,
    /// The note's title in that version (the visible title for locked notes).
    pub title: String,
    /// Encrypted (the note was locked then).
    pub locked: bool,
    /// Same text as the note has now (ignoring front matter such as the
    /// pinned flag). Only set by [`Library::versions`].
    pub current: bool,
    /// Hash of the whole file text.
    #[serde(skip)]
    pub hash: String,
    /// Hash of the body (without front matter).
    #[serde(skip)]
    pub body_hash: String,
}

/// A version's text for showing it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VersionDoc {
    pub ts: Millis,
    pub reason: Reason,
    pub title: String,
    /// Markdown body without front matter. For a locked version read with
    /// [`Library::read_version`]: the encrypted body.
    pub body: String,
    pub locked: bool,
    /// Absolute folder to resolve relative image links against.
    pub dir: String,
}

/// A note deleted permanently (or deleted outside the app) that history still has.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeletedNote {
    pub id: String,
    /// Title of its newest version.
    pub title: String,
    /// When it was deleted (or found missing).
    pub deleted: Millis,
    /// When its newest version was saved.
    pub updated: Millis,
    pub locked: bool,
    pub versions: usize,
}

/// What a change replaced, for [`HistoryStore::record_change`].
#[derive(Debug, Clone, Copy)]
pub enum Prev<'a> {
    /// Unknown (or a new note).
    None,
    /// Only its content hash is known (it's gone from disk already).
    Hash(&'a str),
    /// The full text it replaced.
    Text(&'a str),
}

/// A stored version with its text.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub ts: Millis,
    pub reason: Reason,
    pub title: String,
    pub locked: bool,
    /// The note's path when it was saved ("" if unknown).
    pub path: String,
    pub text: String,
}

/// A change found by a scan, recorded once the scan is applied.
#[derive(Debug)]
pub(crate) struct Seen {
    pub id: String,
    pub path: String,
    pub prev_hash: String,
    pub text: String,
}

struct Newest {
    rowid: i64,
    ts: Millis,
    taken: Millis,
    reason: Option<Reason>,
    hash: String,
}

type Clock = Arc<dyn Fn() -> Millis + Send + Sync>;

/// A version as retention sees it: (rowid, ts, size in bytes).
type VersionRow = (i64, Millis, i64);

/// The version history of one notes folder. Attach it to the library with
/// [`Library::set_history`]; the library then saves versions by itself.
pub struct HistoryStore {
    conn: Connection,
    actor: Actor,
    clock: Clock,
    /// Plain versions of a note that got locked were just deleted: once that
    /// is committed, the database's journal (WAL) is emptied too, so no copy
    /// of the plain text stays there.
    scrub: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for HistoryStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryStore")
            .field("actor", &self.actor)
            .finish()
    }
}

/// The key for a notes folder: a hash of its absolute path.
pub fn folder_key(notes_root: &Path) -> String {
    let abs = std::path::absolute(notes_root).unwrap_or_else(|_| notes_root.to_path_buf());
    let s = abs.to_string_lossy();
    let trimmed = s.trim_end_matches(['/', '\\']);
    short_hash(if trimmed.is_empty() { &s } else { trimmed })
}

fn is_damaged(e: &Error) -> bool {
    matches!(e, Error::Db(rusqlite::Error::SqliteFailure(f, _))
        if matches!(f.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

fn locked_text(text: &str) -> bool {
    note::parse(text).fm.locked
}

/// Title, lock state and body hash of a file text.
fn describe(text: &str) -> (String, bool, String) {
    let p = note::parse(text);
    (
        lock::title_of(&p.fm, &p.body),
        p.fm.locked,
        content_hash(&p.body),
    )
}

fn next_ts(last: Option<Millis>, now: Millis) -> Millis {
    match last {
        Some(l) => now.max(l + 1),
        None => now,
    }
}

/// Retention for one note: which of its versions (`ts`, newest first) to
/// keep at time `now`. `deleted`: when the note was deleted, if it was.
pub fn keep_flags(ts: &[Millis], now: Millis, deleted: Option<Millis>) -> Vec<bool> {
    let mut keep = vec![false; ts.len()];
    if deleted.is_some_and(|d| now - d > KEEP_DELETED) {
        return keep;
    }
    let mut hours = HashSet::new();
    let mut days = HashSet::new();
    let mut kept = 0;
    for (i, &t) in ts.iter().enumerate() {
        let age = now - t;
        let wanted = i < KEEP_MIN
            || age <= KEEP_ALL
            || (age <= KEEP_HOURLY && !hours.contains(&t.div_euclid(HOUR)))
            || (age > KEEP_HOURLY && age <= KEEP_DAILY && !days.contains(&t.div_euclid(DAY)));
        if wanted && kept < MAX_VERSIONS {
            keep[i] = true;
            kept += 1;
            hours.insert(t.div_euclid(HOUR));
            days.insert(t.div_euclid(DAY));
        }
    }
    keep
}

/// Applies [`MAX_NOTE_HISTORY_BYTES`] to `keep` (from [`keep_flags`]): going
/// from the newest version (`sizes` in the same order, newest first), the
/// versions that no longer fit are dropped. The newest kept one always stays.
pub fn keep_within_size(sizes: &[u64], keep: &mut [bool]) {
    let mut total = 0u64;
    let mut full = false;
    for (k, &size) in keep.iter_mut().zip(sizes) {
        if !*k {
            continue;
        }
        let first = total == 0;
        total = total.saturating_add(size.max(1));
        if full || (!first && total > MAX_NOTE_HISTORY_BYTES) {
            // This one and every older one.
            full = true;
            *k = false;
        }
    }
}

impl HistoryStore {
    /// The database file for a notes folder inside `history_dir` (normally
    /// `<app data>/history`).
    pub fn file_for(history_dir: &Path, notes_root: &Path) -> PathBuf {
        history_dir.join(format!("{}.sqlite", folder_key(notes_root)))
    }

    /// Opens (or creates) the history of the notes folder `notes_root`.
    pub fn open_for_folder(history_dir: &Path, notes_root: &Path) -> Result<Self> {
        Self::open(&Self::file_for(history_dir, notes_root))
    }

    /// The notes folder is moving from `from` to `to` (Android: from inside
    /// Notter to a visible folder, or back): copies its history to where the
    /// history of `to` is kept, so the versions come along. The copy is made
    /// from the database as it is now (`VACUUM INTO`), so nothing deleted
    /// (like the plain versions of a note that got locked) comes along. A
    /// history already kept for `to` is replaced. False if `from` had none.
    pub fn copy_for_moved_folder(history_dir: &Path, from: &Path, to: &Path) -> Result<bool> {
        let src = Self::file_for(history_dir, from);
        let dest = Self::file_for(history_dir, to);
        if !src.exists() {
            return Ok(false);
        }
        if src == dest {
            return Ok(true);
        }
        for suffix in ["", "-wal", "-shm"] {
            let mut name = dest.clone().into_os_string();
            name.push(suffix);
            match std::fs::remove_file(PathBuf::from(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let conn = Connection::open(&src)?;
        conn.execute("VACUUM INTO ?1", params![dest.to_string_lossy()])?;
        Ok(true)
    }

    /// Opens (or creates) a history database. A damaged one is moved aside
    /// (`….damaged-<time>`) and a new one started.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match Connection::open(path)
            .map_err(Error::from)
            .and_then(Self::init)
        {
            Err(e) if is_damaged(&e) => {
                let mut aside = path.as_os_str().to_owned();
                aside.push(format!(".damaged-{}", note::now_ms()));
                std::fs::rename(path, PathBuf::from(aside))?;
                Self::init(Connection::open(path)?)
            }
            r => r,
        }
    }

    /// A history kept in memory (tests, tools).
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(3))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::Invalid(
                "The version history was written by a newer version of Notter.".into(),
            ));
        }
        // secure_delete: deleted versions are overwritten with zeros instead of
        // staying readable in free space (locking a note deletes its plain
        // versions, which must not be recoverable from the file afterwards).
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS versions(
                rowid INTEGER PRIMARY KEY,
                note TEXT NOT NULL,
                ts INTEGER NOT NULL,
                taken INTEGER NOT NULL,
                reason TEXT NOT NULL,
                hash TEXT NOT NULL,
                body_hash TEXT NOT NULL,
                size INTEGER NOT NULL,
                locked INTEGER NOT NULL,
                title TEXT NOT NULL,
                path TEXT NOT NULL,
                text TEXT NOT NULL
             );
             CREATE UNIQUE INDEX IF NOT EXISTS versions_note_ts ON versions(note, ts);
             CREATE TABLE IF NOT EXISTS gone(note TEXT PRIMARY KEY, at INTEGER NOT NULL);
             PRAGMA user_version=1;",
        )?;
        Ok(Self {
            conn,
            actor: Actor::App,
            clock: Arc::new(note::now_ms),
            scrub: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// After plain versions were deleted (and committed): moves everything
    /// from the journal into the database and empties the journal, so the
    /// deleted text (zeroed in the database by secure_delete) doesn't stay in
    /// it either. Best effort: another program reading the history at that
    /// moment can keep part of the journal until the next time.
    fn scrub_if_needed(&self) {
        use std::sync::atomic::Ordering;
        if self.scrub.swap(false, Ordering::SeqCst) {
            let _ = self
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }
    }

    pub fn actor(&self) -> Actor {
        self.actor
    }

    /// Who saves through this store (the app by default).
    pub fn set_actor(&mut self, actor: Actor) {
        self.actor = actor;
    }

    /// Replaces the clock (tests).
    pub fn set_clock(&mut self, clock: impl Fn() -> Millis + Send + Sync + 'static) {
        self.clock = Arc::new(clock);
    }

    fn now(&self) -> Millis {
        (self.clock)()
    }

    /// The reason saves through this store get.
    pub fn edit_reason(&self) -> Reason {
        match self.actor {
            Actor::App => Reason::Edit,
            Actor::Ai => Reason::Ai,
        }
    }

    /// Runs `f` in a write transaction (taken right away, so two processes
    /// can't both decide based on the same newest version).
    fn tx<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f() {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                self.scrub_if_needed();
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                self.scrub.store(false, std::sync::atomic::Ordering::SeqCst);
                Err(e)
            }
        }
    }

    fn newest(&self, id: &str) -> Result<Option<Newest>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT rowid, ts, taken, reason, hash FROM versions
                 WHERE note=?1 ORDER BY ts DESC LIMIT 1",
            )?
            .query_row([id], |r| {
                Ok(Newest {
                    rowid: r.get(0)?,
                    ts: r.get(1)?,
                    taken: r.get(2)?,
                    reason: Reason::parse(&r.get::<_, String>(3)?),
                    hash: r.get(4)?,
                })
            })
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        &self,
        id: &str,
        path: &str,
        text: &str,
        hash: &str,
        reason: Reason,
        ts: Millis,
        now: Millis,
    ) -> Result<()> {
        let (title, locked, body_hash) = describe(text);
        self.conn
            .prepare_cached(
                "INSERT INTO versions(note, ts, taken, reason, hash, body_hash, size, locked, title, path, text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?
            .execute(params![
                id,
                ts,
                now,
                reason.as_str(),
                hash,
                body_hash,
                text.len() as i64,
                locked,
                title,
                path,
                text
            ])?;
        Ok(())
    }

    /// After adding a version: the note isn't deleted any more, and old
    /// versions are thinned out.
    fn added(&self, id: &str, now: Millis) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM gone WHERE note=?1")?
            .execute([id])?;
        self.thin(id, now)?;
        Ok(())
    }

    fn thin(&self, id: &str, now: Millis) -> Result<usize> {
        let rows: Vec<VersionRow> = self
            .conn
            .prepare_cached("SELECT rowid, ts, size FROM versions WHERE note=?1 ORDER BY ts DESC")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let deleted: Option<Millis> = self
            .conn
            .prepare_cached("SELECT at FROM gone WHERE note=?1")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        self.drop_unkept(&rows, now, deleted)
    }

    /// Deletes the versions (of one note, newest first) that the retention
    /// rules and the size limit don't keep.
    fn drop_unkept(
        &self,
        rows: &[VersionRow],
        now: Millis,
        deleted: Option<Millis>,
    ) -> Result<usize> {
        let ts: Vec<Millis> = rows.iter().map(|r| r.1).collect();
        let sizes: Vec<u64> = rows.iter().map(|r| r.2.max(0) as u64).collect();
        let mut keep = keep_flags(&ts, now, deleted);
        keep_within_size(&sizes, &mut keep);
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM versions WHERE rowid=?1")?;
        let mut n = 0;
        for (row, k) in rows.iter().zip(keep) {
            if !k {
                stmt.execute([row.0])?;
                n += 1;
            }
        }
        Ok(n)
    }

    fn forget_unlocked_in(&self, id: &str) -> Result<usize> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM versions WHERE note=?1 AND locked=0")?
            .execute([id])?;
        if n > 0 {
            self.scrub.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(n)
    }

    fn snapshot_in(&self, id: &str, path: &str, text: &str, reason: Reason) -> Result<bool> {
        let now = self.now();
        let hash = content_hash(text);
        let newest = self.newest(id)?;
        if newest.as_ref().is_some_and(|n| n.hash == hash) {
            return Ok(false);
        }
        self.insert(
            id,
            path,
            text,
            &hash,
            reason,
            next_ts(newest.map(|n| n.ts), now),
            now,
        )?;
        self.added(id, now)?;
        Ok(true)
    }

    fn change_in(
        &self,
        id: &str,
        path: &str,
        prev: Prev<'_>,
        new: &str,
        reason: Reason,
    ) -> Result<()> {
        let now = self.now();
        let new_hash = content_hash(new);
        let new_locked = locked_text(new);
        if new_locked {
            self.forget_unlocked_in(id)?;
        }
        let newest = self.newest(id)?;
        if newest.as_ref().is_some_and(|n| n.hash == new_hash) {
            return Ok(());
        }
        let prev_hash = match prev {
            Prev::None => None,
            Prev::Hash(h) => Some(h.to_string()),
            Prev::Text(t) => Some(content_hash(t)),
        };
        if let Some(n) = &newest
            && n.reason == Some(reason)
            && now - n.taken < EDIT_WINDOW
            && now >= n.taken
            && prev_hash.as_deref() == Some(n.hash.as_str())
        {
            // Same editing period: the version follows the text.
            let (title, locked, body_hash) = describe(new);
            self.conn
                .prepare_cached(
                    "UPDATE versions SET ts=?2, hash=?3, body_hash=?4, size=?5, locked=?6, title=?7,
                     path=?8, text=?9 WHERE rowid=?1",
                )?
                .execute(params![
                    n.rowid,
                    now.max(n.ts),
                    new_hash,
                    body_hash,
                    new.len() as i64,
                    locked,
                    title,
                    path,
                    new
                ])?;
            return Ok(());
        }
        let mut last = newest.as_ref().map(|n| n.ts);
        if let Prev::Text(old) = prev
            && newest.as_ref().map(|n| n.hash.as_str()) != prev_hash.as_deref()
            && !(new_locked && !locked_text(old))
        {
            // What it replaced was never saved: keep it first.
            let ts = next_ts(last, now);
            self.insert(
                id,
                path,
                old,
                prev_hash.as_deref().unwrap_or_default(),
                reason,
                ts,
                now,
            )?;
            last = Some(ts);
        }
        self.insert(id, path, new, &new_hash, reason, next_ts(last, now), now)?;
        self.added(id, now)
    }

    // -- public API -------------------------------------------------------------

    /// Saves `text` (a note's current file text, about to be replaced or
    /// deleted) unless it already is the newest version. True if it was saved.
    pub fn snapshot(&self, id: &str, text: &str, reason: Reason) -> Result<bool> {
        self.snapshot_at(id, "", text, reason)
    }

    /// [`HistoryStore::snapshot`] for a note at `path` (relative to the notes
    /// folder; used to fix image links when the note has moved since).
    pub fn snapshot_at(&self, id: &str, path: &str, text: &str, reason: Reason) -> Result<bool> {
        self.tx(|| self.snapshot_in(id, path, text, reason))
    }

    /// Records that note `id` (at `path`) now has the text `new` because of
    /// `reason` (an edit, an AI edit, another program): the rolling version
    /// described in the module docs. `prev` is what it replaced.
    pub fn record_change(
        &self,
        id: &str,
        path: &str,
        prev: Prev<'_>,
        new: &str,
        reason: Reason,
    ) -> Result<()> {
        self.tx(|| self.change_in(id, path, prev, new, reason))
    }

    /// Changes found by a scan, in one transaction.
    pub(crate) fn record_seen(&self, seen: &[Seen], gone: &[String]) -> Result<()> {
        if seen.is_empty() && gone.is_empty() {
            return Ok(());
        }
        self.tx(|| {
            for s in seen {
                self.change_in(
                    &s.id,
                    &s.path,
                    Prev::Hash(&s.prev_hash),
                    &s.text,
                    Reason::External,
                )?;
            }
            for id in gone {
                self.mark_gone_in(id)?;
            }
            Ok(())
        })
    }

    /// The versions of a note, newest first.
    pub fn list(&self, id: &str) -> Result<Vec<Version>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT ts, size, reason, title, locked, hash, body_hash FROM versions
             WHERE note=?1 ORDER BY ts DESC",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(Version {
                ts: r.get(0)?,
                size: r.get::<_, i64>(1)? as u64,
                reason: Reason::parse(&r.get::<_, String>(2)?).unwrap_or(Reason::Edit),
                title: r.get(3)?,
                locked: r.get(4)?,
                current: false,
                hash: r.get(5)?,
                body_hash: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The file text of a version.
    pub fn read(&self, id: &str, ts: Millis) -> Result<String> {
        Ok(self.entry(id, ts)?.text)
    }

    pub(crate) fn entry(&self, id: &str, ts: Millis) -> Result<Entry> {
        self.conn
            .prepare_cached(
                "SELECT reason, title, locked, path, text FROM versions WHERE note=?1 AND ts=?2",
            )?
            .query_row(params![id, ts], |r| {
                Ok(Entry {
                    ts,
                    reason: Reason::parse(&r.get::<_, String>(0)?).unwrap_or(Reason::Edit),
                    title: r.get(1)?,
                    locked: r.get(2)?,
                    path: r.get(3)?,
                    text: r.get(4)?,
                })
            })
            .optional()?
            // Shown as "version not found" (it may have been tidied away since).
            .ok_or_else(|| Error::NotFound("version".into()))
    }

    /// Deletes a note's plain-text versions (it was just locked), leaving no
    /// copy of them in the database file or its journal.
    pub fn forget_unlocked(&self, id: &str) -> Result<usize> {
        let n = self.forget_unlocked_in(id);
        self.scrub_if_needed();
        n
    }

    fn mark_gone_in(&self, id: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT OR IGNORE INTO gone(note, at)
                 SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM versions WHERE note=?1)",
            )?
            .execute(params![id, self.now()])?;
        Ok(())
    }

    /// Remembers that a note was deleted (its versions are then kept for
    /// [`KEEP_DELETED`]). Does nothing for notes without versions.
    pub fn mark_gone(&self, id: &str) -> Result<()> {
        self.mark_gone_in(id)
    }

    /// The note exists again.
    pub fn unmark_gone(&self, id: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM gone WHERE note=?1")?
            .execute([id])?;
        Ok(())
    }

    /// Deleted notes that still have versions, most recently deleted first.
    pub fn gone_notes(&self) -> Result<Vec<DeletedNote>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT g.note, g.at, v.title, v.ts, v.locked,
                    (SELECT COUNT(*) FROM versions c WHERE c.note = g.note)
             FROM gone g JOIN versions v ON v.note = g.note
             WHERE v.ts = (SELECT MAX(ts) FROM versions m WHERE m.note = g.note)
             ORDER BY g.at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DeletedNote {
                id: r.get(0)?,
                deleted: r.get(1)?,
                title: r.get(2)?,
                updated: r.get(3)?,
                locked: r.get(4)?,
                versions: r.get::<_, i64>(5)? as usize,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ids of the notes marked as deleted.
    pub fn gone_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached("SELECT note FROM gone")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Applies the retention rules to every note (normally done as versions
    /// are added; run this now and then, e.g. at startup, for notes that
    /// haven't changed in a while). Returns the number of versions deleted.
    pub fn prune(&self) -> Result<usize> {
        let now = self.now();
        self.tx(|| {
            let gone: HashMap<String, Millis> = self
                .conn
                .prepare("SELECT note, at FROM gone")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut by_note: HashMap<String, Vec<VersionRow>> = HashMap::new();
            {
                let mut stmt = self
                    .conn
                    .prepare("SELECT note, rowid, ts, size FROM versions ORDER BY note, ts DESC")?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    by_note
                        .entry(r.get(0)?)
                        .or_default()
                        .push((r.get(1)?, r.get(2)?, r.get(3)?));
                }
            }
            let mut n = 0;
            for (id, rows) in &by_note {
                n += self.drop_unkept(rows, now, gone.get(id).copied())?;
            }
            self.conn.execute(
                "DELETE FROM gone WHERE note NOT IN (SELECT note FROM versions)",
                [],
            )?;
            Ok(n)
        })
    }
}

// ---------------------------------------------------------------------------
// The library side: hooks called by Library's write paths, and the history API
// ---------------------------------------------------------------------------

fn no_history() -> Error {
    Error::Invalid("Version history isn't available.".into())
}

impl Library {
    /// The library saved `new` for note `id` (an edit in the app, or by the AI
    /// add-on) in place of `old`. History errors never stop a save.
    pub(crate) fn history_edit(&self, id: &str, path: &str, old: Option<&str>, new: &str) {
        if let Some(h) = &self.history {
            let prev = old.map_or(Prev::None, Prev::Text);
            let _ = h.record_change(id, path, prev, new, h.edit_reason());
        }
    }

    /// `old` (the note's text at `path`) is about to be replaced by `new`
    /// (`None`: deleted) because of `reason`.
    pub(crate) fn history_before(
        &self,
        id: &str,
        path: &str,
        old: Option<&str>,
        new: Option<&str>,
        reason: Reason,
    ) {
        let Some(h) = &self.history else { return };
        let new_locked = new.is_some_and(locked_text);
        let _ = h.tx(|| {
            if new_locked {
                h.forget_unlocked_in(id)?;
            }
            if let Some(old) = old
                && !(new_locked && !locked_text(old))
            {
                h.snapshot_in(id, path, old, reason)?;
            }
            Ok(())
        });
    }

    /// A scan found `text` (now at `path`) for a known note whose text had the
    /// hash `prev_hash`. Recorded when the scan is applied.
    pub(crate) fn history_seen(&mut self, id: &str, path: &str, prev_hash: &str, text: String) {
        if self.history.as_ref().is_some_and(|h| h.actor == Actor::App) {
            self.history_scan.push(Seen {
                id: id.to_string(),
                path: path.to_string(),
                prev_hash: prev_hash.to_string(),
                text,
            });
        }
    }

    /// Records what the last scan found (changed and vanished notes).
    pub(crate) fn history_scan_done(&mut self, gone: &[String]) {
        let seen = std::mem::take(&mut self.history_scan);
        if let Some(h) = &self.history
            && h.actor == Actor::App
        {
            let _ = h.record_seen(&seen, gone);
        }
    }

    /// The note was just locked: no readable copies may stay behind.
    pub(crate) fn history_locked(&self, id: &str) {
        if let Some(h) = &self.history {
            let _ = h.forget_unlocked(id);
        }
        // The search index just swapped the note's text for its title: empty
        // its journal too (its deleted text is zeroed by secure_delete).
        self.index.checkpoint();
    }

    /// The note at `meta` is about to be deleted permanently.
    pub(crate) fn history_purge(&self, meta: &NoteMeta) {
        let Some(h) = &self.history else { return };
        let text = crate::library::read_note_text(&self.abs(&meta.path)).ok();
        let _ = h.tx(|| {
            if let Some(text) = &text {
                h.snapshot_in(&meta.id, &meta.path, text, Reason::Delete)?;
            }
            h.mark_gone_in(&meta.id)
        });
    }

    fn history_store(&self) -> Result<&HistoryStore> {
        self.history.as_ref().ok_or_else(no_history)
    }

    /// The path a version's links should be shown for: where the note is now,
    /// or where it was if it's gone.
    fn version_target(&self, id: &str, entry: &Entry) -> String {
        self.get(id)
            .map(|m| m.path.clone())
            .unwrap_or_else(|| entry.path.clone())
    }

    /// The versions of a note (also of a deleted one), newest first. Those
    /// with the same text as the note has now have `current` set.
    pub fn versions(&self, id: &str) -> Result<Vec<Version>> {
        let mut list = self.history_store()?.list(id)?;
        if let Some(m) = self.get(id)
            && let Ok(text) = crate::library::read_note_text(&self.abs(&m.path))
        {
            let body = content_hash(&note::parse(&text).body);
            for v in &mut list {
                v.current = v.body_hash == body;
            }
        }
        Ok(list)
    }

    /// A version for showing. Locked versions come back encrypted (`locked`
    /// set); open them with [`Library::read_locked_version`].
    pub fn read_version(&self, id: &str, ts: Millis) -> Result<VersionDoc> {
        let e = self.history_store()?.entry(id, ts)?;
        let target = self.version_target(id, &e);
        let parsed = note::parse(&e.text);
        let body = if e.locked || e.path.is_empty() {
            parsed.body
        } else {
            rewrite_attachment_links(&parsed.body, depth(dir_of(&e.path)), depth(dir_of(&target)))
        };
        Ok(VersionDoc {
            ts: e.ts,
            reason: e.reason,
            title: e.title,
            body,
            locked: e.locked,
            dir: self.abs(dir_of(&target)).to_string_lossy().into_owned(),
        })
    }

    /// Which key a locked version needs (so it can be derived before taking
    /// the library lock).
    pub fn version_key_info(&self, id: &str, ts: Millis) -> Result<KeyInfo> {
        let e = self.history_store()?.entry(id, ts)?;
        if !e.locked {
            return Err(Error::Invalid("This version isn't locked.".into()));
        }
        Ok(lock::parse_body(&note::parse(&e.text).body)?.sealed.key)
    }

    /// Decrypts a locked version (`body` is the plain Markdown).
    pub fn read_locked_version(
        &self,
        id: &str,
        ts: Millis,
        keys: &mut dyn KeySource,
    ) -> Result<VersionDoc> {
        let e = self.history_store()?.entry(id, ts)?;
        if !e.locked {
            return Err(Error::Invalid("This version isn't locked.".into()));
        }
        let target = self.version_target(id, &e);
        let parsed = note::parse(&e.text);
        let locked = lock::parse_body(&parsed.body)?;
        let key = keys.key_for(&locked.sealed.key)?;
        let plain = lock::open_body(&key, &locked, &parsed.fm)?.text;
        // Links inside the encrypted part are stored as seen from the top level.
        let plain = rewrite_attachment_links(&plain, 0, depth(dir_of(&target)));
        Ok(VersionDoc {
            ts: e.ts,
            reason: e.reason,
            title: e.title,
            body: plain,
            locked: true,
            dir: self.abs(dir_of(&target)).to_string_lossy().into_owned(),
        })
    }

    /// Puts an older version back. The current text is saved first (reason
    /// `restore`), so this can be undone. The note keeps its id and folder;
    /// its file name follows the restored title, like any save.
    ///
    /// A version of a locked note is restored as it is (still encrypted, with
    /// the key it had then). A version whose lock state differs from the
    /// note's is refused: restoring a plain version must not quietly unlock a
    /// locked note (and a locked version can't be turned into plain text here).
    ///
    /// A note that no longer exists (deleted permanently) is brought back with
    /// the same id, in the folder it was in.
    pub fn restore_version(&mut self, id: &str, ts: Millis) -> Result<NoteMeta> {
        let e = self.history_store()?.entry(id, ts)?;
        let Some(meta) = self.get(id).cloned() else {
            return self.recreate_from(id, &e);
        };
        let (current, parsed) = self.load_with_text(&meta);
        let old = note::parse(&e.text);
        match (parsed.fm.locked, old.fm.locked) {
            (true, false) => {
                return Err(Error::Invalid(
                    "This version is from before the note was locked. Remove the note's lock \
                     first, then restore it."
                        .into(),
                ));
            }
            (false, true) => {
                return Err(Error::Invalid(
                    "This version was saved while the note was locked. Lock the note again \
                     first, then restore it."
                        .into(),
                ));
            }
            _ => {}
        }
        let body = if old.fm.locked || e.path.is_empty() {
            old.body
        } else {
            rewrite_attachment_links(&old.body, depth(dir_of(&e.path)), depth(dir_of(&meta.path)))
        };
        if current.is_some() && body == parsed.body {
            return Ok(meta);
        }
        if let Some(cur) = &current {
            self.history_before(id, &meta.path, Some(cur), None, Reason::Restore);
        }
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        fm.updated = Some(now_secs_ms().max(fm.updated.unwrap_or(0)));
        let path = if meta.deleted.is_some() {
            meta.path.clone()
        } else {
            self.choose_path(
                dir_of(&meta.path),
                &lock::title_of(&fm, &body),
                Some(&meta.path),
            )
        };
        if current.is_some() {
            self.move_file(&meta.path, &path)?;
        }
        self.write_note(id, &path, &fm, &parsed.lead, &body)
    }

    /// Brings back a note deleted permanently from one of its versions.
    fn recreate_from(&mut self, id: &str, e: &Entry) -> Result<NoteMeta> {
        let parsed = note::parse(&e.text);
        let mut fm = parsed.fm;
        let was_in = if dir_of(&e.path) == TRASH_DIR {
            fm.folder.clone().unwrap_or_default()
        } else {
            dir_of(&e.path).to_string()
        };
        let folder = clean_folder(&was_in);
        fm.id = Some(id.to_string());
        fm.deleted = None;
        fm.folder = None;
        fm.updated = Some(now_secs_ms().max(fm.updated.unwrap_or(0)));
        let body = if fm.locked || e.path.is_empty() {
            parsed.body
        } else {
            rewrite_attachment_links(&parsed.body, depth(dir_of(&e.path)), depth(&folder))
        };
        self.ensure_folder(&folder)?;
        let path = self.choose_path(&folder, &lock::title_of(&fm, &body), None);
        let meta = self.write_note(id, &path, &fm, &parsed.lead, &body)?;
        if let Some(h) = &self.history {
            let _ = h.unmark_gone(id);
        }
        Ok(meta)
    }

    /// Notes deleted permanently (or deleted outside the app) whose versions
    /// are still kept, most recently deleted first.
    pub fn deleted_notes_with_history(&self) -> Result<Vec<DeletedNote>> {
        Ok(self
            .history_store()?
            .gone_notes()?
            .into_iter()
            .filter(|d| self.get(&d.id).is_none())
            .collect())
    }

    /// Applies the retention rules to every note's history.
    pub fn prune_history(&self) -> Result<usize> {
        let Some(h) = &self.history else {
            return Ok(0);
        };
        for id in h.gone_ids()? {
            if self.get(&id).is_some() {
                h.unmark_gone(&id)?;
            }
        }
        h.prune()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Millis = 1_800_000_000_000;

    fn store_at(now: Arc<std::sync::atomic::AtomicI64>) -> HistoryStore {
        let mut h = HistoryStore::open_in_memory().unwrap();
        h.set_clock(move || now.load(std::sync::atomic::Ordering::SeqCst));
        h
    }

    fn clock() -> Arc<std::sync::atomic::AtomicI64> {
        Arc::new(std::sync::atomic::AtomicI64::new(T0))
    }

    fn set(c: &std::sync::atomic::AtomicI64, t: Millis) {
        c.store(t, std::sync::atomic::Ordering::SeqCst);
    }

    fn text(body: &str) -> String {
        format!("---\nid: N1\npinned: false\n---\n{body}")
    }

    #[test]
    fn history_comes_along_when_the_folder_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("history");
        let (inside, visible) = (tmp.path().join("notes"), tmp.path().join("Notter"));
        let h = HistoryStore::open_for_folder(&dir, &inside).unwrap();
        h.record_change("N1", "A.md", Prev::None, &text("# A\n"), Reason::Edit)
            .unwrap();
        assert!(HistoryStore::copy_for_moved_folder(&dir, &inside, &visible).unwrap());
        // While the old one is still open (the library keeps it until the switch).
        let moved = HistoryStore::open_for_folder(&dir, &visible).unwrap();
        assert_eq!(moved.list("N1").unwrap().len(), 1);
        drop((h, moved));
        // Moving back replaces what was left there.
        assert!(HistoryStore::copy_for_moved_folder(&dir, &visible, &inside).unwrap());
        let back = HistoryStore::open_for_folder(&dir, &inside).unwrap();
        assert_eq!(back.list("N1").unwrap().len(), 1);
        // Nothing to copy.
        let elsewhere = tmp.path().join("other");
        assert!(!HistoryStore::copy_for_moved_folder(&dir, &elsewhere, &inside).unwrap());
    }

    #[test]
    fn snapshots_skip_repeats() {
        let c = clock();
        let h = store_at(c.clone());
        assert!(h.snapshot("N1", &text("# A\n"), Reason::Sync).unwrap());
        assert!(!h.snapshot("N1", &text("# A\n"), Reason::Delete).unwrap());
        set(&c, T0 + 1);
        assert!(h.snapshot("N1", &text("# B\n"), Reason::Sync).unwrap());
        // Same as an older one but not the newest: kept (A, B, A).
        assert!(h.snapshot("N1", &text("# A\n"), Reason::Restore).unwrap());
        let list = h.list("N1").unwrap();
        assert_eq!(
            list.iter().map(|v| v.title.as_str()).collect::<Vec<_>>(),
            ["A", "B", "A"]
        );
        // Timestamps are unique even within the same millisecond.
        assert!(list.windows(2).all(|w| w[0].ts > w[1].ts));
        assert_eq!(list[0].reason, Reason::Restore);
        assert_eq!(h.read("N1", list[1].ts).unwrap(), text("# B\n"));
        assert!(matches!(h.read("N1", 1), Err(Error::NotFound(_))));
        assert!(h.list("other").unwrap().is_empty());
    }

    #[test]
    fn editing_keeps_one_version_per_ten_minutes() {
        let c = clock();
        let h = store_at(c.clone());
        let v0 = text("# Plan\n");
        // Autosave every 600 ms for 25 minutes.
        let mut prev = v0.clone();
        let mut t = T0;
        let mut i = 0;
        while t < T0 + 25 * MINUTE {
            set(&c, t);
            let next = text(&format!("# Plan\n\nword {i}\n"));
            h.record_change("N1", "Plan.md", Prev::Text(&prev), &next, Reason::Edit)
                .unwrap();
            prev = next;
            t += 600;
            i += 1;
        }
        let list = h.list("N1").unwrap();
        // The text from before editing, then one version per 10-minute period
        // (0-10, 10-20, 20-25), the newest being the latest text.
        assert_eq!(list.len(), 4, "{list:#?}");
        assert_eq!(h.read("N1", list[3].ts).unwrap(), v0);
        assert_eq!(h.read("N1", list[0].ts).unwrap(), prev);
        assert!(list.iter().all(|v| v.reason == Reason::Edit));
        // The last version of each period is its final text.
        let first_period = h.read("N1", list[2].ts).unwrap();
        assert!(first_period.contains(&format!("word {}", 10 * MINUTE / 600 - 1)));

        // A new editing session later: no extra copy of the text before it (it's
        // already the newest version), one new version.
        set(&c, T0 + 2 * HOUR);
        let later = text("# Plan\n\nlater\n");
        h.record_change("N1", "Plan.md", Prev::Text(&prev), &later, Reason::Edit)
            .unwrap();
        assert_eq!(h.list("N1").unwrap().len(), 5);

        // Something else changed the file in between (not recorded): what it
        // had is saved before the edit replaces it.
        set(&c, T0 + 2 * HOUR + MINUTE);
        let outside = text("# Plan\n\nchanged elsewhere\n");
        let mine = text("# Plan\n\nmine\n");
        h.record_change("N1", "Plan.md", Prev::Text(&outside), &mine, Reason::Edit)
            .unwrap();
        let list = h.list("N1").unwrap();
        assert_eq!(list.len(), 7);
        assert_eq!(h.read("N1", list[1].ts).unwrap(), outside);
        assert_eq!(h.read("N1", list[0].ts).unwrap(), mine);
    }

    #[test]
    fn another_reason_starts_a_new_version() {
        let c = clock();
        let h = store_at(c.clone());
        let a = text("# A\n");
        let b = text("# B\n");
        let x = text("# X\n");
        h.record_change("N1", "A.md", Prev::None, &a, Reason::Edit)
            .unwrap();
        set(&c, T0 + 1000);
        h.record_change("N1", "A.md", Prev::Text(&a), &x, Reason::Ai)
            .unwrap();
        set(&c, T0 + 2000);
        h.record_change("N1", "A.md", Prev::Text(&x), &b, Reason::Edit)
            .unwrap();
        let reasons: Vec<Reason> = h.list("N1").unwrap().iter().map(|v| v.reason).collect();
        assert_eq!(reasons, [Reason::Edit, Reason::Ai, Reason::Edit]);
    }

    #[test]
    fn locking_removes_plain_versions() {
        let c = clock();
        let h = store_at(c.clone());
        let plain = text("# Bank\n\nPIN 1234\n");
        h.record_change("N1", "Bank.md", Prev::None, &plain, Reason::Edit)
            .unwrap();
        set(&c, T0 + HOUR);
        let locked = "---\nid: N1\npinned: false\nlocked: true\n---\n# Bank\n\n~~~notter-locked\nv1\nAAAA\n~~~\n";
        h.record_change("N1", "Bank.md", Prev::Text(&plain), locked, Reason::Sync)
            .unwrap();
        let list = h.list("N1").unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].locked);
        assert_eq!(list[0].title, "Bank");
    }

    #[test]
    fn retention_thins_old_versions() {
        let now = T0;
        // Newest first: every 10 minutes for 100 days.
        let ts: Vec<Millis> = (0..100 * 24 * 6).map(|i| now - i * 10 * MINUTE).collect();
        let keep = keep_flags(&ts, now, None);
        let kept: Vec<Millis> = ts
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(kept.len(), MAX_VERSIONS);
        assert!(kept.iter().all(|t| now - t <= KEEP_DAILY));
        // Everything from the last day...
        assert_eq!(
            kept.iter().filter(|t| now - **t <= KEEP_ALL).count(),
            24 * 6 + 1
        );
        // ...then at most one per hour.
        let hourly: Vec<Millis> = kept
            .iter()
            .filter(|t| now - **t > KEEP_ALL && now - **t <= KEEP_HOURLY)
            .map(|t| t.div_euclid(HOUR))
            .collect();
        let unique: HashSet<&Millis> = hourly.iter().collect();
        assert_eq!(unique.len(), hourly.len());

        // Without the cap: one per day up to 90 days, nothing older.
        let ts: Vec<Millis> = (0..200).map(|i| now - i * DAY - 5 * HOUR).collect();
        let keep = keep_flags(&ts, now, None);
        let kept: Vec<Millis> = ts
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(kept.len(), 90);
        assert!(kept.iter().all(|t| now - t <= KEEP_DAILY));

        // The 5 most recent stay, however old.
        let ts: Vec<Millis> = (0..8).map(|i| now - 400 * DAY - i * DAY).collect();
        assert_eq!(
            keep_flags(&ts, now, None),
            [true, true, true, true, true, false, false, false]
        );
        // Deleted notes: kept 90 days after deletion, then gone entirely.
        assert!(
            keep_flags(&ts, now, Some(now - 30 * DAY))
                .iter()
                .any(|k| *k)
        );
        assert!(
            keep_flags(&ts, now, Some(now - 91 * DAY))
                .iter()
                .all(|k| !k)
        );
    }

    #[test]
    fn thinning_happens_as_versions_are_added() {
        let c = clock();
        let h = store_at(c.clone());
        // One snapshot every 20 minutes for 3 days.
        for i in 0..(3 * 24 * 3) {
            set(&c, T0 + i * 20 * MINUTE);
            h.snapshot("N1", &text(&format!("# v{i}\n")), Reason::Sync)
                .unwrap();
        }
        let now = T0 + (3 * 24 * 3 - 1) * 20 * MINUTE;
        let list = h.list("N1").unwrap();
        let recent = list.iter().filter(|v| now - v.ts <= KEEP_ALL).count();
        let older = list.len() - recent;
        assert_eq!(recent, 3 * 24 + 1);
        assert!((47..=49).contains(&older), "{older} hourly versions");
        // Nothing to do afterwards.
        assert_eq!(h.prune().unwrap(), 0);
        // 100 days later only the 5 most recent are left.
        set(&c, now + 100 * DAY);
        h.prune().unwrap();
        assert_eq!(h.list("N1").unwrap().len(), KEEP_MIN);
    }

    #[test]
    fn deleted_notes_are_remembered() {
        let c = clock();
        let h = store_at(c.clone());
        h.mark_gone("N1").unwrap(); // no versions: nothing to remember
        assert!(h.gone_notes().unwrap().is_empty());
        h.snapshot("N1", &text("# Old\n"), Reason::Edit).unwrap();
        set(&c, T0 + 1000);
        h.snapshot("N1", &text("# Last words\n"), Reason::Delete)
            .unwrap();
        set(&c, T0 + 5000);
        h.mark_gone("N1").unwrap();
        let gone = h.gone_notes().unwrap();
        assert_eq!(
            gone,
            [DeletedNote {
                id: "N1".into(),
                title: "Last words".into(),
                deleted: T0 + 5000,
                updated: T0 + 1000,
                locked: false,
                versions: 2,
            }]
        );
        set(&c, T0 + 91 * DAY);
        h.prune().unwrap();
        assert!(h.gone_notes().unwrap().is_empty());
        assert!(h.list("N1").unwrap().is_empty());
    }

    #[test]
    fn folder_key_ignores_trailing_separators() {
        assert_eq!(
            folder_key(Path::new("/home/me/Notes")),
            folder_key(Path::new("/home/me/Notes/"))
        );
        assert_ne!(
            folder_key(Path::new("/home/me/Notes")),
            folder_key(Path::new("/home/me/Other"))
        );
        assert_eq!(folder_key(Path::new("/home/me/Notes")).len(), 16);
    }

    #[test]
    fn file_store_survives_reopening() {
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("Notes");
        let file = HistoryStore::file_for(&tmp.path().join("history"), &notes);
        {
            let h = HistoryStore::open_for_folder(&tmp.path().join("history"), &notes).unwrap();
            h.snapshot("N1", &text("# Kept\n"), Reason::Edit).unwrap();
        }
        assert!(file.exists());
        let h = HistoryStore::open(&file).unwrap();
        assert_eq!(h.list("N1").unwrap()[0].title, "Kept");

        // A damaged file is moved aside, not deleted.
        drop(h);
        let _ = std::fs::remove_file(file.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(file.with_extension("sqlite-shm"));
        std::fs::write(&file, b"this is not a database, just some bytes........").unwrap();
        let h = HistoryStore::open(&file).unwrap();
        assert!(h.list("N1").unwrap().is_empty());
        let aside = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".damaged-"));
        assert!(aside);
    }
}
