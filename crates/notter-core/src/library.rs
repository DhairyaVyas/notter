//! The notes library: the notes folder on disk plus its search index.
//!
//! The folder is the single source of truth. Every change goes to the Markdown
//! files first; the index is updated afterwards and can always be rebuilt.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::csvtext::{self, LinkedTable};
use crate::folder_colors::{self, FolderColors};
use crate::hidden_folders::{self, HiddenFolders};
use crate::history::{HistoryStore, Reason, Seen};
use crate::index::{Index, SearchHit};
use crate::lock::{self, KeyInfo, KeySource, LockKey};
use crate::names::{safe_name, strip_dedup_suffix, unique_dir_name, unique_file_name};
use crate::note::{self, FrontMatter, Millis};
use crate::{ATTACHMENTS_DIR, Error, Result, TRASH_DIR};

/// Notes bigger than this are ignored (they're not hand-written notes).
pub(crate) const MAX_NOTE_BYTES: u64 = 10 * 1024 * 1024;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NoteMeta {
    pub id: String,
    /// Path relative to the notes folder, always with `/`: "Work/Meeting.md".
    pub path: String,
    /// The folder shown in the app ("" = top level). For deleted notes: where it came from.
    pub folder: String,
    /// Derived from the first line. Empty for a blank note.
    pub title: String,
    pub preview: String,
    pub created: Millis,
    pub updated: Millis,
    pub pinned: bool,
    /// Set when the note is in Recently Deleted.
    pub deleted: Option<Millis>,
    pub math: Option<bool>,
    /// Password-locked: the body is encrypted, `preview` is empty and only
    /// the title is searchable. Open it with [`Library::read_locked`].
    pub locked: bool,
    /// What the note contains, for search filters like `has:todo`: see [`note::flags`].
    pub flags: u8,
    #[serde(skip)]
    pub mtime: i64,
    #[serde(skip)]
    pub size: u64,
    /// Content hash of the whole file (used by sync).
    #[serde(skip)]
    pub hash: String,
}

impl NoteMeta {
    /// A plain conflict copy of a note locked elsewhere, kept out of sync
    /// until it is locked (see [`lock::hold_copy`]).
    pub fn held(&self) -> bool {
        self.flags & lock::HELD_FLAG != 0
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteDoc {
    #[serde(flatten)]
    pub meta: NoteMeta,
    /// Markdown body without front matter.
    pub body: String,
    /// Absolute folder of the note file (to resolve relative image links).
    pub dir: String,
    /// Locked notes: something to tell the user when it opens (its encrypted
    /// part was made for another note, see [`lock::Opened::foreign`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// What changed during a scan or sync, so the UI can refresh.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub folders_changed: bool,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty() && !self.folders_changed
    }
    pub fn merge(&mut self, other: Changes) {
        self.changed.extend(other.changed);
        self.removed.extend(other.removed);
        self.folders_changed |= other.folders_changed;
    }
}

/// Result of walking the notes folder (done without holding the library lock).
#[derive(Debug, Default)]
pub struct ScanResult {
    root_exists: bool,
    /// Files that are new or changed since the snapshot, with their text.
    files: Vec<ScannedFile>,
    /// Paths whose size and modification time match the snapshot.
    unchanged: HashSet<String>,
    folders: BTreeSet<String>,
    /// Partial scans (from the file watcher) only look at some paths: these
    /// are the ones that no longer exist. `None` for a full scan.
    missing: Option<HashSet<String>>,
    /// One batch of a full scan ([`ScanPlan::next_batch`]): index these files
    /// but don't forget any notes yet (the rest of the folder isn't read yet).
    batch: bool,
}

impl ScanResult {
    /// Number of new or changed files this result will index.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

/// A walked notes folder whose new/changed files haven't been read yet.
/// Reading happens in batches so a big first scan can show notes as they come in.
#[derive(Debug, Default)]
pub struct ScanPlan {
    root: PathBuf,
    root_exists: bool,
    pending: std::collections::VecDeque<String>,
    /// Paths known to exist: unchanged ones plus everything read so far.
    present: HashSet<String>,
    folders: BTreeSet<String>,
    total: usize,
}

#[derive(Debug)]
struct ScannedFile {
    path: String,
    mtime: i64,
    size: u64,
    text: String,
}

/// What [`Library::reencrypt_locked`] did (password change).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Reencrypted {
    pub reencrypted: usize,
    /// Locked notes that were left as they were: locked with another
    /// password (or damaged).
    pub skipped: Vec<String>,
}

/// Paths -> (mtime, size) as last seen, used to skip unchanged files when scanning.
pub type StatSnapshot = HashMap<String, (i64, u64)>;

pub struct Library {
    root: PathBuf,
    pub(crate) index: Index,
    notes: HashMap<String, NoteMeta>,
    folders: BTreeSet<String>,
    /// Version history (see crate::history), if attached.
    pub(crate) history: Option<HistoryStore>,
    /// Changes the current scan found, recorded in history once it's applied.
    pub(crate) history_scan: Vec<Seen>,
    /// Called when the reminders change (see [`Library::set_reminders_hook`]).
    reminders_hook: Option<RemindersHook>,
    /// Plain attachments removed because a locked note got an encrypted copy
    /// (`_attachments/.retired`, loaded when first needed): sync must not
    /// bring them back. See [`Library::list_attachments`].
    retired: Option<BTreeSet<String>>,
}

/// See [`Library::set_reminders_hook`].
pub type RemindersHook = std::sync::Arc<dyn Fn() + Send + Sync>;

// ---------------------------------------------------------------------------
// Path helpers
// ---------------------------------------------------------------------------

pub(crate) fn dir_of(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn file_name_of(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(_, f)| f).unwrap_or(rel)
}

fn stem_of(rel: &str) -> &str {
    let name = file_name_of(rel);
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

pub(crate) fn depth(dir: &str) -> usize {
    if dir.is_empty() {
        0
    } else {
        dir.split('/').count()
    }
}

fn is_trash_path(rel: &str) -> bool {
    rel.starts_with(&format!("{TRASH_DIR}/"))
}

/// Cleans a folder path coming from the UI or from sync: safe segment names,
/// no `..`, no reserved folders.
pub fn clean_folder(path: &str) -> String {
    path.split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .map(safe_name)
        .filter(|s| !crate::names::is_reserved_dir_name(s))
        .collect::<Vec<_>>()
        .join("/")
}

/// A folder path for a per-folder setting (colour, hidden), or a plain error.
fn folder_setting_path(path: &str) -> Result<String> {
    folder_colors::clean_path(path).ok_or_else(|| {
        if !path.is_empty() && clean_folder(path) == path {
            Error::Invalid(
                "This folder's path is too long for that. Use a shorter folder name.".into(),
            )
        } else {
            Error::Invalid(format!("\"{path}\" isn't a folder"))
        }
    })
}

/// Whether `id` can be a note id: 1 to 64 letters, digits, `-` or `_`. Ids
/// become file and storage names (`.notter/e/<id>` with encrypted sync), so
/// anything else (`..`, slashes, control characters, a huge id) gets a new one.
pub(crate) fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A short, stable hex hash of a string (e.g. to name a file after a path).
pub fn short_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex()[..16].to_string()
}

pub(crate) fn content_hash(text: &str) -> String {
    let h = blake3::hash(text.as_bytes());
    h.to_hex()[..32].to_string()
}

fn mtime_ms(md: &fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn now_secs_ms() -> Millis {
    note::now_ms() / 1000 * 1000
}

/// Text for the search index: the body as plain text, then the rows of the
/// CSV/TSV files it links (see crate::csvtext), which are also returned.
/// Locked notes: only the visible title, never anything from the encrypted
/// part or the files it links.
fn index_text(root: &Path, path: &str, fm: &FrontMatter, body: &str) -> (String, Vec<LinkedTable>) {
    if fm.locked {
        let mut t = lock::title_of(fm, body);
        t.push('\n');
        (t, Vec::new())
    } else {
        let mut t = note::plain_text(body);
        let tables = csvtext::append_linked_tables(root, path, body, &mut t);
        (t, tables)
    }
}

/// The error for a note file over [`MAX_NOTE_BYTES`].
pub(crate) fn too_big() -> Error {
    Error::Invalid(
        "This note is bigger than 10 MB, so Notter doesn't open or change it. Open it with another app."
            .into(),
    )
}

/// Opens `path` only if it is a regular file (not a symbolic link or anything
/// else), returning the open file and its metadata. On Linux, macOS and
/// Android the file opened is checked to be the one looked at, so a link
/// swapped in between can't be followed.
pub(crate) fn open_regular(path: &Path) -> std::io::Result<(fs::File, fs::Metadata)> {
    let not_regular =
        || std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file");
    let before = fs::symlink_metadata(path)?;
    if !before.file_type().is_file() {
        return Err(not_regular());
    }
    let file = fs::File::open(path)?;
    let md = file.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (md.dev(), md.ino()) != (before.dev(), before.ino()) {
            return Err(not_regular());
        }
    }
    if !md.is_file() {
        return Err(not_regular());
    }
    Ok((file, md))
}

/// Reads a note file, refusing one bigger than [`MAX_NOTE_BYTES`] (it isn't a
/// note, and reading it whole could use up the memory).
pub(crate) fn read_note_text(path: &Path) -> Result<String> {
    use std::io::Read;
    let file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > MAX_NOTE_BYTES {
        return Err(too_big());
    }
    let mut text = String::with_capacity(len as usize);
    file.take(MAX_NOTE_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_NOTE_BYTES {
        // It grew while being read.
        return Err(too_big());
    }
    Ok(text)
}

/// Writes a file atomically (temp file + rename), retrying briefly if another
/// program (antivirus, indexer) has it locked.
pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".notter-{}.tmp", ulid::Ulid::generate()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    let mut last_err = None;
    for delay in [0u64, 10, 50, 150, 400] {
        if delay > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay));
        }
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(last_err.expect("at least one attempt"))
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut last_err = None;
    for delay in [0u64, 10, 50, 150, 400] {
        if delay > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay));
        }
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.expect("at least one attempt"))
}

/// Rewrites relative links to `_attachments/` when a note moves between folder depths.
pub fn rewrite_attachment_links(body: &str, from_depth: usize, to_depth: usize) -> String {
    if from_depth == to_depth {
        return body.to_string();
    }
    let old = format!("{}{ATTACHMENTS_DIR}/", "../".repeat(from_depth));
    let new = format!("{}{ATTACHMENTS_DIR}/", "../".repeat(to_depth));
    body.replace(&format!("]({old}"), &format!("]({new}"))
        .replace(&format!("](<{old}"), &format!("](<{new}"))
}

// ---------------------------------------------------------------------------
// Scanning (no lock needed)
// ---------------------------------------------------------------------------

/// Walks the notes folder and reads every note file that is new or changed
/// compared to `known`. Safe to call from a background thread.
pub fn scan(root: &Path, known: &StatSnapshot) -> ScanResult {
    plan_scan(root, known).finish()
}

/// Walks the notes folder (fast: names and sizes only) and works out which
/// files need reading. Read them with [`ScanPlan::next_batch`] / [`ScanPlan::finish`].
pub fn plan_scan(root: &Path, known: &StatSnapshot) -> ScanPlan {
    let mut plan = ScanPlan {
        root: root.to_path_buf(),
        root_exists: root.is_dir(),
        ..Default::default()
    };
    if !plan.root_exists {
        return plan;
    }
    let walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            if e.file_type().is_dir() {
                if e.depth() == 1 && name == TRASH_DIR {
                    return true;
                }
                return !crate::names::is_reserved_dir_name(&name);
            }
            !name.starts_with('.')
        });
    for entry in walker.filter_map(|e| e.ok()) {
        if entry.depth() == 0 {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let rel: String = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let in_trash = is_trash_path(&rel) || rel == TRASH_DIR;
        if entry.file_type().is_dir() {
            if !in_trash {
                plan.folders.insert(rel);
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let is_md = rel
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"));
        // Notes in the trash live directly inside it.
        if !is_md || (in_trash && entry.depth() != 2) {
            continue;
        }
        let Ok(md) = entry.metadata() else { continue };
        if md.len() > MAX_NOTE_BYTES {
            continue;
        }
        let stat = (mtime_ms(&md), md.len());
        if known.get(&rel) == Some(&stat) {
            plan.present.insert(rel);
        } else {
            plan.pending.push_back(rel);
        }
    }
    plan.total = plan.pending.len();
    plan
}

impl ScanPlan {
    /// Files that need reading (new or changed since the last scan).
    pub fn total(&self) -> usize {
        self.total
    }

    /// Files not read yet.
    pub fn remaining(&self) -> usize {
        self.pending.len()
    }

    /// Reads the next `n` files as a batch that can be applied on its own with
    /// [`Library::apply_scan`]. `None` when everything has been read.
    pub fn next_batch(&mut self, n: usize) -> Option<ScanResult> {
        if self.pending.is_empty() || !self.root_exists {
            return None;
        }
        let n = n.clamp(1, self.pending.len());
        let paths: Vec<String> = self.pending.drain(..n).collect();
        let files = read_files(&self.root, paths);
        let result = ScanResult {
            root_exists: true,
            files,
            unchanged: self.present.clone(),
            folders: self.folders.clone(),
            missing: None,
            batch: true,
        };
        self.present
            .extend(result.files.iter().map(|f| f.path.clone()));
        Some(result)
    }

    /// Reads whatever is left and returns the final result, which also forgets
    /// notes whose files are gone.
    pub fn finish(mut self) -> ScanResult {
        let paths: Vec<String> = self.pending.drain(..).collect();
        let files = read_files(&self.root, paths);
        ScanResult {
            root_exists: self.root_exists,
            files,
            unchanged: self.present,
            folders: self.folders,
            missing: None,
            batch: false,
        }
    }
}

/// Adds " (copy)" to the first line of a note (its title), unless that line is
/// something a suffix would break (a table row, a code fence, HTML, an image).
fn copy_title(body: &str) -> String {
    let Some(start) = body.find(|c: char| !c.is_whitespace()) else {
        return body.to_string();
    };
    let line_start = body[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = body[line_start..]
        .find('\n')
        .map_or(body.len(), |i| line_start + i);
    let line = body[line_start..line_end].trim_end();
    let t = line.trim_start();
    if t.starts_with('|')
        || t.starts_with("```")
        || t.starts_with("~~~")
        || t.starts_with('<')
        || t.starts_with("![")
    {
        return body.to_string();
    }
    let line = line.trim_end_matches('\\').trim_end();
    format!("{}{line} (copy){}", &body[..line_start], &body[line_end..])
}

/// Reads one note file at `path`, which must be a regular file (never a link)
/// of at most [`MAX_NOTE_BYTES`] and valid UTF-8 (otherwise it isn't a note we
/// can edit safely). The stat is taken from the open file, so it matches the text.
fn read_regular_note(path: &Path) -> Option<(String, fs::Metadata)> {
    use std::io::Read;
    let (file, md) = open_regular(path).ok()?;
    if md.len() > MAX_NOTE_BYTES {
        return None;
    }
    let mut text = String::with_capacity(md.len() as usize);
    file.take(MAX_NOTE_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_NOTE_BYTES).then_some((text, md))
}

/// Reads one note file for a scan. The scan only lists regular files, but one
/// could have been swapped for a link since: links are never followed.
fn read_note_file(root: &Path, rel: String) -> Option<ScannedFile> {
    let (text, md) = read_regular_note(&root.join(&rel))?;
    Some(ScannedFile {
        path: rel,
        mtime: mtime_ms(&md),
        size: md.len(),
        text,
    })
}

/// Reads files on several threads (opening thousands of small files one by
/// one is slow, especially with Windows' virus scanner looking at each one).
/// Keeps the input order.
fn read_files(root: &Path, paths: Vec<String>) -> Vec<ScannedFile> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    if paths.len() < 32 || threads == 1 {
        return paths
            .into_iter()
            .filter_map(|p| read_note_file(root, p))
            .collect();
    }
    let chunk = paths.len().div_ceil(threads);
    let mut chunks: Vec<Vec<String>> = Vec::new();
    let mut it = paths.into_iter().peekable();
    while it.peek().is_some() {
        chunks.push(it.by_ref().take(chunk).collect());
    }
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|c| {
                s.spawn(move || {
                    c.into_iter()
                        .filter_map(|p| read_note_file(root, p))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

/// Looks only at specific files (from the file watcher). Returns `None` when
/// a full [`scan`] is needed instead (a folder changed, or too many paths).
pub fn scan_paths(root: &Path, paths: &[PathBuf], known: &StatSnapshot) -> Option<ScanResult> {
    if paths.len() > 200 || !root.is_dir() {
        return None;
    }
    let mut result = ScanResult {
        root_exists: true,
        missing: Some(HashSet::new()),
        ..Default::default()
    };
    for abs in paths {
        let Ok(rel) = abs.strip_prefix(root) else {
            continue;
        };
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.is_empty() {
            return None;
        }
        let name = parts.last().expect("non-empty");
        let in_trash = parts[0] == TRASH_DIR;
        // Ignore our temp files, hidden files and attachments entirely.
        if name.starts_with('.') && !(in_trash && parts.len() == 1) {
            continue;
        }
        if parts
            .iter()
            .enumerate()
            .any(|(i, p)| crate::names::is_reserved_dir_name(p) && !(i == 0 && p == TRASH_DIR))
        {
            continue;
        }
        let rel = parts.join("/");
        let is_md = name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"));
        // Links are never followed (the full scan doesn't follow them either):
        // a link named like a note could point anywhere, such as at a file
        // with passwords, which would then be indexed, rewritten and synced.
        match fs::symlink_metadata(abs) {
            Ok(md) if md.is_dir() => return None,
            Ok(md) if md.is_file() && is_md => {
                if in_trash && parts.len() != 2 {
                    continue;
                }
                if md.len() > MAX_NOTE_BYTES {
                    // Too big to be a note now: forget it, as a full scan
                    // does, rather than keep showing its old text.
                    if known.contains_key(&rel) {
                        result.missing.as_mut().expect("partial").insert(rel);
                    }
                    continue;
                }
                if known.get(&rel) == Some(&(mtime_ms(&md), md.len())) {
                    continue;
                }
                match read_regular_note(abs) {
                    Some((text, md)) => result.files.push(ScannedFile {
                        path: rel,
                        mtime: mtime_ms(&md),
                        size: md.len(),
                        text,
                    }),
                    None => {
                        // Gone, grown past the limit or replaced by a link since
                        // it was looked at. (Not valid UTF-8: not a note we can
                        // edit safely, so it is left as it was.)
                        let gone = fs::symlink_metadata(abs)
                            .map_or(true, |md| !md.is_file() || md.len() > MAX_NOTE_BYTES);
                        if gone && known.contains_key(&rel) {
                            result.missing.as_mut().expect("partial").insert(rel);
                        }
                    }
                }
            }
            Ok(_) => {
                // A link (or something else that isn't a regular file) where a
                // note was: the note is gone as far as Notter is concerned.
                if is_md && known.contains_key(&rel) {
                    result.missing.as_mut().expect("partial").insert(rel);
                }
            }
            Err(_) => {
                if is_md {
                    result.missing.as_mut().expect("partial").insert(rel);
                } else if !known.keys().any(|k| k.starts_with(&format!("{rel}/"))) {
                    // Something that wasn't a note vanished: nothing to do.
                } else {
                    // A folder containing notes vanished.
                    return None;
                }
            }
        }
    }
    Some(result)
}

impl Library {
    /// Opens the library using the cached index (fast). Call [`scan`] +
    /// [`Library::apply_scan`] afterwards to pick up changes made while the app was closed.
    pub fn open(root: impl Into<PathBuf>, index_path: &Path) -> Result<Self> {
        let root = root.into();
        let index = Index::open(index_path, &root.to_string_lossy())?;
        Self::with_index(root, index)
    }

    /// Opens with an in-memory index (tests, tools).
    pub fn open_in_memory(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let index = Index::open_in_memory(&root.to_string_lossy())?;
        Self::with_index(root, index)
    }

    fn with_index(root: PathBuf, index: Index) -> Result<Self> {
        fs::create_dir_all(&root)?;
        let (notes, folders) = index.load()?;
        Ok(Self {
            root,
            index,
            notes: notes.into_iter().map(|m| (m.id.clone(), m)).collect(),
            folders: folders.into_iter().collect(),
            history: None,
            history_scan: Vec::new(),
            reminders_hook: None,
            retired: None,
        })
    }

    /// `hook` is called (with the library locked: keep it quick, e.g. wake a
    /// thread) whenever a reminder is added, removed or changed, or a note
    /// with reminders gets another title: by an edit, a scan or sync.
    pub fn set_reminders_hook(&mut self, hook: Option<RemindersHook>) {
        self.reminders_hook = hook;
    }

    fn reminders_changed(&self) {
        if let Some(hook) = &self.reminders_hook {
            hook();
        }
    }

    /// Stores the reminders of a note just indexed (`old_title`: its title before).
    fn index_reminders(
        &self,
        meta: &NoteMeta,
        old_title: Option<&str>,
        fm: &FrontMatter,
        body: &str,
    ) -> Result<()> {
        let found = crate::reminders::of_note(fm, body);
        let changed = self.index.set_reminders(meta, &found)?;
        let renamed = !found.is_empty() && old_title != Some(meta.title.as_str());
        if changed || renamed {
            self.reminders_changed();
        }
        Ok(())
    }

    /// Attaches a version history: from then on the library saves versions
    /// by itself (see crate::history). `None` turns it off.
    pub fn set_history(&mut self, history: Option<HistoryStore>) {
        self.history = history;
    }

    pub fn history(&self) -> Option<&HistoryStore> {
        self.history.as_ref()
    }

    /// Convenience: full scan + apply in one call (tests, first start).
    pub fn rescan(&mut self) -> Result<Changes> {
        let result = scan(&self.root, &self.stat_snapshot());
        self.apply_scan(result)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in rel.split('/').filter(|s| !s.is_empty()) {
            p.push(inside_part(part).as_ref());
        }
        p
    }

    pub fn stat_snapshot(&self) -> StatSnapshot {
        self.notes
            .values()
            .map(|m| (m.path.clone(), (m.mtime, m.size)))
            .collect()
    }

    // -- queries -----------------------------------------------------------

    pub fn get(&self, id: &str) -> Option<&NoteMeta> {
        self.notes.get(id)
    }

    pub fn list(&self) -> Vec<NoteMeta> {
        self.notes.values().cloned().collect()
    }

    pub fn metas(&self) -> impl Iterator<Item = &NoteMeta> {
        self.notes.values()
    }

    pub fn folders(&self) -> Vec<String> {
        self.folders.iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn search(&self, query: &str) -> Result<Vec<SearchHit>> {
        self.index.search(query, 5000, 60)
    }

    fn meta(&self, id: &str) -> Result<&NoteMeta> {
        self.notes
            .get(id)
            .ok_or_else(|| Error::NotFound(format!("note {id}")))
    }

    /// Reads a note for the editor.
    pub fn read(&self, id: &str) -> Result<NoteDoc> {
        let meta = self.meta(id)?.clone();
        let text = read_note_text(&self.abs(&meta.path))?;
        let parsed = note::parse(&text);
        Ok(NoteDoc {
            dir: self.abs(dir_of(&meta.path)).to_string_lossy().into_owned(),
            meta,
            body: parsed.body,
            warning: None,
        })
    }

    /// The whole file text (front matter + body), e.g. for sync.
    pub fn read_raw(&self, id: &str) -> Result<String> {
        let meta = self.meta(id)?;
        read_note_text(&self.abs(&meta.path))
    }

    // -- scanning ------------------------------------------------------------

    /// Applies the result of [`scan`]: indexes new/changed files, forgets
    /// deleted ones, and adds missing front matter to files that lack it.
    pub fn apply_scan(&mut self, scan: ScanResult) -> Result<Changes> {
        let mut changes = Changes::default();
        if !scan.root_exists {
            // Folder unavailable (e.g. unplugged drive): keep what we know.
            return Ok(changes);
        }
        let partial = scan.missing.is_some();
        let batch = scan.batch;
        let missing = scan.missing.unwrap_or_default();
        let touched: HashSet<String> = scan
            .files
            .iter()
            .map(|f| f.path.clone())
            .chain(missing.iter().cloned())
            .collect();
        self.index.begin()?;
        let outcome = (|| -> Result<()> {
            // Paths known to still exist unchanged. In a partial scan that is
            // every note we didn't look at.
            let present: HashSet<String> = if partial {
                self.notes
                    .values()
                    .map(|m| m.path.clone())
                    .filter(|p| !touched.contains(p))
                    .collect()
            } else {
                scan.unchanged.clone()
            };
            let mut seen = present.clone();
            // Ids already claimed by unchanged files (they win duplicate-id contests).
            let mut claimed: HashSet<String> = self
                .notes
                .values()
                .filter(|m| present.contains(&m.path))
                .map(|m| m.id.clone())
                .collect();
            for f in scan.files {
                seen.insert(f.path.clone());
                if let Some(id) = self.ingest(f, &mut claimed)? {
                    changes.changed.push(id);
                }
            }
            // A batch of a bigger scan: the rest of the folder isn't read yet,
            // so nothing counts as gone until the final part.
            let gone: Vec<String> = if batch {
                Vec::new()
            } else {
                self.notes
                    .values()
                    .filter(|m| {
                        let path_gone = if partial {
                            missing.contains(&m.path)
                        } else {
                            !seen.contains(&m.path)
                        };
                        path_gone && !claimed.contains(&m.id)
                    })
                    .map(|m| m.id.clone())
                    .collect()
            };
            if !gone.is_empty() {
                // Their reminders go with them.
                self.reminders_changed();
            }
            for id in gone {
                self.notes.remove(&id);
                self.index.remove(&id)?;
                changes.removed.push(id);
            }
            if !partial && scan.folders != self.folders {
                self.folders = scan.folders;
                self.index
                    .set_folders(&self.folders.iter().cloned().collect::<Vec<_>>())?;
                changes.folders_changed = true;
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => self.index.commit()?,
            Err(e) => {
                let _ = self.index.commit();
                self.history_scan.clear();
                return Err(e);
            }
        }
        self.history_scan_done(&changes.removed);
        if !partial && !batch {
            // Best effort: if it fails, a table's text is only missing from
            // search until the next scan.
            let _ = self.index_arrived_tables();
        }
        Ok(changes)
    }

    /// Indexes one new or changed file. Returns the note id if anything changed.
    fn ingest(&mut self, f: ScannedFile, claimed: &mut HashSet<String>) -> Result<Option<String>> {
        let parsed = note::parse(&f.text);
        let mut fm = parsed.fm.clone();
        let mut rewrite = false;

        let id = match fm.id.clone() {
            Some(id) if valid_id(&id) && !claimed.contains(&id) => id,
            // Not usable as an id: a new one made from it, so every device
            // that sees this file picks the same one.
            Some(bad)
                if !valid_id(&bad) && !claimed.contains(&format!("x{}", short_hash(&bad))) =>
            {
                let id = format!("x{}", short_hash(&bad));
                fm.id = Some(id.clone());
                rewrite = true;
                id
            }
            _ => {
                // Missing id, or a copy of another note's file: give it its own id.
                let id = ulid::Ulid::generate().to_string();
                fm.id = Some(id.clone());
                rewrite = true;
                id
            }
        };
        claimed.insert(id.clone());
        let known = self.notes.get(&id).cloned();

        if fm.created.is_none() {
            fm.created = Some(f.mtime / 1000 * 1000);
            rewrite = true;
        }
        match (&known, fm.updated) {
            (_, None) => {
                fm.updated = Some(f.mtime / 1000 * 1000);
                rewrite = true;
            }
            // Edited by another program without touching `updated`: bump it.
            (Some(k), Some(u)) if u == k.updated && k.hash != content_hash(&f.text) => {
                fm.updated = Some(f.mtime.max(u) / 1000 * 1000);
                rewrite = true;
            }
            _ => {}
        }

        let in_trash = is_trash_path(&f.path);
        if in_trash {
            if fm.deleted.is_none() {
                fm.deleted = Some(now_secs_ms());
                rewrite = true;
            }
        } else if fm.deleted.is_some() || fm.folder.is_some() {
            // Moved out of the trash by hand: it's a normal note again.
            fm.deleted = None;
            fm.folder = None;
            rewrite = true;
        }

        let (text, mtime, size) = if rewrite {
            let text = note::serialize(&fm, &parsed.lead, &parsed.body);
            let abs = self.abs(&f.path);
            // Only rewrite if the file is still exactly what we read; otherwise
            // something else just changed it and a later scan will pick that up.
            // (Never through a link: that would replace the link with a file.)
            let unchanged_since_read = fs::symlink_metadata(&abs)
                .map(|md| md.is_file() && (mtime_ms(&md), md.len()) == (f.mtime, f.size))
                .unwrap_or(false);
            if !unchanged_since_read {
                claimed.remove(&id);
                return Ok(None);
            }
            atomic_write(&abs, text.as_bytes())?;
            let md = fs::metadata(&abs)?;
            (text, mtime_ms(&md), md.len())
        } else {
            (f.text, f.mtime, f.size)
        };

        let meta = self.build_meta(&id, &f.path, &fm, &parsed.body, &text, mtime, size);
        if known.as_ref() == Some(&meta) {
            return Ok(None);
        }
        if let Some(k) = &known
            && k.hash != meta.hash
        {
            // Changed by another program: keep the version it wrote.
            self.history_seen(&id, &f.path, &k.hash, text);
        }
        self.unretire_linked(&f.path, &fm, &parsed.body);
        self.index_note(&meta, &fm, &parsed.body)?;
        self.index
            .set_links(&meta, &crate::links::of_note(&fm, &parsed.body))?;
        let old_title = known.as_ref().map(|k| k.title.as_str());
        self.index_reminders(&meta, old_title, &fm, &parsed.body)?;
        self.notes.insert(id.clone(), meta);
        Ok(Some(id))
    }

    /// Puts a note's text (and that of the tables it links) into the search index.
    fn index_note(&self, meta: &NoteMeta, fm: &FrontMatter, body: &str) -> Result<()> {
        let (text, tables) = index_text(&self.root, &meta.path, fm, body);
        self.index.upsert(meta, &text)?;
        self.index.set_tables(&meta.id, &tables)
    }

    /// Indexes again the notes linking a CSV/TSV file that wasn't there when
    /// they were indexed but is now (sync can bring a note before the file it
    /// links). Returns their ids. Cheap when nothing is missing.
    pub fn index_arrived_tables(&mut self) -> Result<Vec<String>> {
        let arrived: Vec<String> = self
            .index
            .missing_tables()?
            .into_iter()
            .filter(|f| self.abs(f).is_file())
            .collect();
        if arrived.is_empty() {
            return Ok(Vec::new());
        }
        let ids = self.index.notes_linking_tables(&arrived)?;
        self.index.begin()?;
        let result = (|| -> Result<()> {
            for id in &ids {
                let Some(meta) = self.notes.get(id) else {
                    continue;
                };
                // Changed since it was indexed: the next scan indexes it anyway.
                let Ok(text) = read_note_text(&self.abs(&meta.path)) else {
                    continue;
                };
                if content_hash(&text) != meta.hash {
                    continue;
                }
                let parsed = note::parse(&text);
                self.index_note(meta, &parsed.fm, &parsed.body)?;
            }
            Ok(())
        })();
        self.index.commit()?;
        result.map(|()| ids)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_meta(
        &self,
        id: &str,
        path: &str,
        fm: &FrontMatter,
        body: &str,
        text: &str,
        mtime: i64,
        size: u64,
    ) -> NoteMeta {
        let in_trash = is_trash_path(path);
        NoteMeta {
            id: id.to_string(),
            path: path.to_string(),
            folder: if in_trash {
                fm.folder.clone().unwrap_or_default()
            } else {
                dir_of(path).to_string()
            },
            title: lock::title_of(fm, body),
            preview: if fm.locked {
                String::new()
            } else {
                note::derive_preview(body)
            },
            created: fm.created.unwrap_or(mtime),
            updated: fm.updated.unwrap_or(mtime),
            pinned: fm.pinned,
            deleted: if in_trash { fm.deleted } else { None },
            math: fm.math,
            locked: fm.locked,
            flags: if fm.locked {
                0
            } else if lock::is_held(fm) {
                note::flags(body) | lock::HELD_FLAG
            } else {
                note::flags(body)
            },
            mtime,
            size,
            hash: content_hash(text),
        }
    }

    // -- writing -------------------------------------------------------------

    /// Writes a note file and updates the in-memory list and the index.
    pub(crate) fn write_note(
        &mut self,
        id: &str,
        path: &str,
        fm: &FrontMatter,
        lead: &str,
        body: &str,
    ) -> Result<NoteMeta> {
        let text = note::serialize(fm, lead, body);
        self.write_text(id, path, fm, body, &text)
    }

    fn write_text(
        &mut self,
        id: &str,
        path: &str,
        fm: &FrontMatter,
        body: &str,
        text: &str,
    ) -> Result<NoteMeta> {
        let abs = self.abs(path);
        // Bigger files aren't notes (scans skip them): never write one, and
        // never replace one (it was never read, so its text would be lost).
        if text.len() as u64 > MAX_NOTE_BYTES {
            return Err(Error::Invalid(
                "This note is too big to save: notes can be up to 10 MB.".into(),
            ));
        }
        if fs::symlink_metadata(&abs).is_ok_and(|md| md.len() > MAX_NOTE_BYTES) {
            return Err(too_big());
        }
        atomic_write(&abs, text.as_bytes())?;
        let md = fs::metadata(&abs)?;
        let meta = self.build_meta(id, path, fm, body, text, mtime_ms(&md), md.len());
        self.unretire_linked(path, fm, body);
        self.index_note(&meta, fm, body)?;
        self.index
            .set_links(&meta, &crate::links::of_note(fm, body))?;
        let old_title = self.notes.get(id).map(|k| k.title.clone());
        self.index_reminders(&meta, old_title.as_deref(), fm, body)?;
        self.notes.insert(id.to_string(), meta.clone());
        Ok(meta)
    }

    /// Is `rel` already used by a file (case-insensitively, as on Windows and
    /// macOS), other than the note's own file `except`? `notes`: the paths of
    /// all notes, lowercased.
    fn path_taken(&self, rel: &str, except: Option<&str>, notes: &HashSet<String>) -> bool {
        match except {
            Some(e) if e == rel => false,
            // Only the case changes ("todo" -> "Todo"): free unless another note
            // has that name, or another file has exactly that name (a
            // case-sensitive drive can hold both "todo.md" and "Todo.md").
            Some(e) if e.to_lowercase() == rel.to_lowercase() => {
                let lower = rel.to_lowercase();
                self.notes
                    .values()
                    .any(|m| m.path != e && m.path.to_lowercase() == lower)
                    || self.exact_name_exists(rel)
            }
            _ => notes.contains(&rel.to_lowercase()) || fs::symlink_metadata(self.abs(rel)).is_ok(),
        }
    }

    /// Is there a file or folder named exactly `rel` (same case)? On a
    /// case-insensitive drive, looking up "Todo.md" also finds "todo.md", so
    /// this compares with the names actually in the folder.
    fn exact_name_exists(&self, rel: &str) -> bool {
        let abs = self.abs(rel);
        if fs::symlink_metadata(&abs).is_err() {
            return false;
        }
        let (Some(dir), Some(name)) = (abs.parent(), abs.file_name()) else {
            return true;
        };
        match fs::read_dir(dir) {
            Ok(entries) => entries.flatten().any(|e| e.file_name() == name),
            Err(_) => true,
        }
    }

    /// Chooses the file path for a note with `title` in `dir`, keeping the
    /// current path when its name already matches the title.
    pub(crate) fn choose_path(&self, dir: &str, title: &str, current: Option<&str>) -> String {
        let stem = safe_name(if title.is_empty() { "New Note" } else { title });
        if let Some(cur) = current
            && dir_of(cur) == dir
        {
            let cur_stem = stem_of(cur);
            if cur_stem == stem || strip_dedup_suffix(cur_stem) == stem {
                return cur.to_string();
            }
        }
        // Lowercased once here, not once per name tried ("x 2", "x 3", …).
        let notes: HashSet<String> = self.notes.values().map(|m| m.path.to_lowercase()).collect();
        let name = unique_file_name(&stem, "md", |n| {
            self.path_taken(&join(dir, n), current, &notes)
        });
        join(dir, &name)
    }

    /// Renames a note's file. Never replaces another file: when `to` was taken
    /// in the meantime (or a case-sensitive drive has a file with that exact
    /// name), it fails instead.
    pub(crate) fn move_file(&self, from: &str, to: &str) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let taken = if from.to_lowercase() == to.to_lowercase() {
            self.exact_name_exists(to)
        } else {
            fs::symlink_metadata(self.abs(to)).is_ok()
        };
        if taken {
            return Err(Error::Invalid(format!(
                "Couldn't rename the note's file: \u{201c}{}\u{201d} is already there.",
                file_name_of(to)
            )));
        }
        rename_with_retry(&self.abs(from), &self.abs(to))?;
        Ok(())
    }

    pub(crate) fn ensure_folder(&mut self, folder: &str) -> Result<()> {
        if folder.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(self.abs(folder))?;
        let mut changed = false;
        let mut acc = String::new();
        for part in folder.split('/') {
            acc = join(&acc, part);
            changed |= self.folders.insert(acc.clone());
        }
        if changed {
            self.index.set_folders(&self.folders())?;
        }
        Ok(())
    }

    /// An empty note with the front matter rebuilt from the index (its file vanished).
    fn rebuilt(meta: &NoteMeta) -> note::ParsedNote {
        note::ParsedNote {
            fm: FrontMatter {
                id: Some(meta.id.clone()),
                created: Some(meta.created),
                updated: Some(meta.updated),
                pinned: meta.pinned,
                deleted: meta.deleted,
                folder: meta.deleted.map(|_| meta.folder.clone()),
                math: meta.math,
                locked: false,
                extra: Vec::new(),
            },
            has_front_matter: true,
            lead: String::new(),
            body: String::new(),
        }
    }

    /// Reads and parses the note's file, or rebuilds front matter from the
    /// index if it vanished. Fails when the file is there but can't be read
    /// (for example it grew past 10 MB): writing the rebuilt note would lose its text.
    fn load_parsed(&self, meta: &NoteMeta) -> Result<note::ParsedNote> {
        match read_note_text(&self.abs(&meta.path)) {
            Ok(text) => Ok(note::parse(&text)),
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(Self::rebuilt(meta))
            }
            Err(e) => Err(e),
        }
    }

    /// The note's file text and its parts (`None` and the front matter rebuilt
    /// from the index if the file vanished or can't be read; a file over 10 MB
    /// is never read, and [`Library::write_text`] then refuses to replace it).
    pub(crate) fn load_with_text(&self, meta: &NoteMeta) -> (Option<String>, note::ParsedNote) {
        match read_note_text(&self.abs(&meta.path)) {
            Ok(text) => {
                let parsed = note::parse(&text);
                (Some(text), parsed)
            }
            Err(_) => (None, Self::rebuilt(meta)),
        }
    }

    /// Creates a new note in `folder` ("" = top level).
    pub fn create(&mut self, folder: &str, body: &str) -> Result<NoteMeta> {
        let folder = clean_folder(folder);
        self.ensure_folder(&folder)?;
        let now = now_secs_ms();
        let id = ulid::Ulid::generate().to_string();
        let fm = FrontMatter {
            id: Some(id.clone()),
            created: Some(now),
            updated: Some(now),
            ..Default::default()
        };
        let path = self.choose_path(&folder, &note::derive_title(body), None);
        self.write_note(&id, &path, &fm, "", body)
    }

    /// Makes a copy of a note in the same folder, titled "<title> (copy)".
    /// The copy is a new note (own id and dates, not pinned).
    pub fn duplicate(&mut self, id: &str) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        if meta.deleted.is_some() {
            return Err(Error::Invalid(
                "Restore the note before duplicating it.".into(),
            ));
        }
        let parsed = self.load_parsed(&meta)?;
        let body = copy_title(&parsed.body);
        let now = now_secs_ms();
        let new_id = ulid::Ulid::generate().to_string();
        let mut fm = parsed.fm.clone();
        // A locked copy keeps the original's encrypted part: record whose it is.
        lock::mark_copy(&mut fm, &parsed.body);
        fm.id = Some(new_id.clone());
        fm.created = Some(now);
        fm.updated = Some(now);
        fm.pinned = false;
        let path = self.choose_path(dir_of(&meta.path), &lock::title_of(&fm, &body), None);
        self.write_note(&new_id, &path, &fm, &parsed.lead, &body)
    }

    /// Saves new body text (autosave). Renames the file when the title changed.
    /// Refuses locked notes (they are saved with [`Library::save_locked`]).
    pub fn save_body(&mut self, id: &str, body: &str) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        let (old, parsed) = self.load_with_text(&meta);
        if meta.locked || parsed.fm.locked {
            return Err(Error::Invalid(
                "This note is locked. Open it with its password to edit it.".into(),
            ));
        }
        if parsed.body == body && self.abs(&meta.path).exists() {
            return Ok(meta);
        }
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        fm.updated = Some(now_secs_ms().max(fm.updated.unwrap_or(0)));
        let path = if meta.deleted.is_some() {
            meta.path.clone()
        } else {
            self.choose_path(
                dir_of(&meta.path),
                &note::derive_title(body),
                Some(&meta.path),
            )
        };
        if self.abs(&meta.path).exists() {
            self.move_file(&meta.path, &path)?;
        }
        self.write_edit(id, &path, &fm, &parsed.lead, body, old.as_deref())
    }

    /// Writes a note the user (or the AI add-on) edited, keeping a version.
    fn write_edit(
        &mut self,
        id: &str,
        path: &str,
        fm: &FrontMatter,
        lead: &str,
        body: &str,
        old: Option<&str>,
    ) -> Result<NoteMeta> {
        let text = note::serialize(fm, lead, body);
        self.history_edit(id, path, old, &text);
        self.write_text(id, path, fm, body, &text)
    }

    fn update_front_matter(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut FrontMatter),
    ) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        let parsed = self.load_parsed(&meta)?;
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        f(&mut fm);
        self.write_note(id, &meta.path, &fm, &parsed.lead, &parsed.body)
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> Result<NoteMeta> {
        self.update_front_matter(id, |fm| fm.pinned = pinned)
    }

    /// Per-note math toggle: `None` = follow the global setting.
    pub fn set_math(&mut self, id: &str, math: Option<bool>) -> Result<NoteMeta> {
        self.update_front_matter(id, |fm| fm.math = math)
    }

    /// Moves a note (not in the trash) to another folder.
    pub fn move_note(&mut self, id: &str, folder: &str) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        if meta.deleted.is_some() {
            return Err(Error::Invalid("restore the note before moving it".into()));
        }
        let folder = clean_folder(folder);
        if folder == meta.folder {
            return Ok(meta);
        }
        self.ensure_folder(&folder)?;
        self.relocate(&meta, &folder, |_| {})
    }

    /// Moves the file of `meta` into `dir`, fixing attachment links and
    /// applying `f` to the front matter.
    fn relocate(
        &mut self,
        meta: &NoteMeta,
        dir: &str,
        f: impl FnOnce(&mut FrontMatter),
    ) -> Result<NoteMeta> {
        let parsed = self.load_parsed(meta)?;
        let mut fm = parsed.fm;
        fm.id = Some(meta.id.clone());
        f(&mut fm);
        let body = rewrite_attachment_links(&parsed.body, depth(dir_of(&meta.path)), depth(dir));
        let new_path = self.choose_path(dir, &meta.title, None);
        if self.abs(&meta.path).exists() {
            self.move_file(&meta.path, &new_path)?;
        }
        self.write_note(&meta.id, &new_path, &fm, &parsed.lead, &body)
    }

    /// Moves a note to Recently Deleted.
    pub fn trash(&mut self, id: &str) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        if meta.deleted.is_some() {
            return Ok(meta);
        }
        let origin = meta.folder.clone();
        let now = now_secs_ms();
        self.relocate(&meta, TRASH_DIR, |fm| {
            fm.deleted = Some(now);
            fm.folder = Some(origin);
        })
    }

    /// Brings a note back from Recently Deleted to its original folder.
    pub fn restore(&mut self, id: &str) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        if meta.deleted.is_none() {
            return Ok(meta);
        }
        let folder = clean_folder(&meta.folder);
        self.ensure_folder(&folder)?;
        self.relocate(&meta, &folder, |fm| {
            fm.deleted = None;
            fm.folder = None;
        })
    }

    /// Deletes a note permanently.
    pub fn purge(&mut self, id: &str) -> Result<()> {
        let meta = self.meta(id)?.clone();
        self.history_purge(&meta);
        match fs::remove_file(self.abs(&meta.path)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.notes.remove(id);
        self.index.remove(id)?;
        if meta.deleted.is_none() {
            self.reminders_changed();
        }
        Ok(())
    }

    /// Permanently removes notes that have been in Recently Deleted for more than `days`.
    pub fn purge_expired(&mut self, days: i64) -> Result<Vec<String>> {
        let cutoff = note::now_ms() - days * DAY_MS;
        let expired: Vec<String> = self
            .notes
            .values()
            .filter(|m| m.deleted.is_some_and(|d| d < cutoff))
            .map(|m| m.id.clone())
            .collect();
        for id in &expired {
            self.purge(id)?;
        }
        Ok(expired)
    }

    pub fn empty_trash(&mut self) -> Result<Vec<String>> {
        let ids: Vec<String> = self
            .notes
            .values()
            .filter(|m| m.deleted.is_some())
            .map(|m| m.id.clone())
            .collect();
        for id in &ids {
            self.purge(id)?;
        }
        Ok(ids)
    }

    // -- folders -------------------------------------------------------------

    fn folder_taken(&self, path: &str) -> bool {
        let lower = path.to_lowercase();
        self.abs(path).exists() || self.folders.iter().any(|f| f.to_lowercase() == lower)
    }

    /// Creates a folder inside `parent` ("" = top level). Returns its path.
    pub fn create_folder(&mut self, parent: &str, name: &str) -> Result<String> {
        let parent = clean_folder(parent);
        let name = safe_name(name);
        if crate::names::is_reserved_dir_name(&name) {
            return Err(Error::Invalid(format!("\"{name}\" is a reserved name")));
        }
        let name = unique_dir_name(&name, |n| self.folder_taken(&join(&parent, n)));
        let path = join(&parent, &name);
        self.ensure_folder(&path)?;
        Ok(path)
    }

    /// Renames a folder (keeps it in the same parent). Returns the new path.
    pub fn rename_folder(&mut self, path: &str, new_name: &str) -> Result<String> {
        let path = clean_folder(path);
        let name = safe_name(new_name);
        if crate::names::is_reserved_dir_name(&name) {
            return Err(Error::Invalid(format!("\"{name}\" is a reserved name")));
        }
        let parent = dir_of(&path).to_string();
        if file_name_of(&path) == name {
            return Ok(path);
        }
        let case_only = file_name_of(&path).eq_ignore_ascii_case(&name);
        let name = if case_only {
            name
        } else {
            unique_dir_name(&name, |n| self.folder_taken(&join(&parent, n)))
        };
        let new_path = join(&parent, &name);
        self.relocate_folder(&path, &new_path)?;
        Ok(new_path)
    }

    /// Moves a folder (with everything in it) into `new_parent`. Returns the new path.
    pub fn move_folder(&mut self, path: &str, new_parent: &str) -> Result<String> {
        let path = clean_folder(path);
        let new_parent = clean_folder(new_parent);
        if new_parent == path || new_parent.starts_with(&format!("{path}/")) {
            return Err(Error::Invalid("can't move a folder into itself".into()));
        }
        if dir_of(&path) == new_parent {
            return Ok(path);
        }
        let name = unique_dir_name(file_name_of(&path), |n| {
            self.folder_taken(&join(&new_parent, n))
        });
        let new_path = join(&new_parent, &name);
        self.relocate_folder(&path, &new_path)?;
        Ok(new_path)
    }

    // -- folder colours (see crate::folder_colors) -----------------------------

    pub fn folder_colors(&self) -> FolderColors {
        folder_colors::load(&self.root)
    }

    /// Sets one folder's icon colour (`#rrggbb`), or removes it (`None`).
    pub fn set_folder_color(&mut self, path: &str, color: Option<&str>) -> Result<()> {
        let path = folder_setting_path(path)?;
        let mut colors = self.folder_colors();
        match color {
            None => {
                colors.remove(&path);
            }
            Some(c) => {
                let c = folder_colors::clean_color(c)
                    .ok_or_else(|| Error::Invalid(format!("\"{c}\" isn't a colour")))?;
                if !colors.contains_key(&path) && colors.len() >= folder_colors::MAX_ENTRIES {
                    return Err(Error::Invalid(format!(
                        "You can give at most {} folders a colour.",
                        folder_colors::MAX_ENTRIES
                    )));
                }
                colors.insert(path, c);
            }
        }
        folder_colors::save(&self.root, &colors)
    }

    /// Replaces all folder colours (sync).
    pub fn set_folder_colors(&mut self, colors: &FolderColors) -> Result<()> {
        folder_colors::save(&self.root, &folder_colors::cleaned(colors))
    }

    /// Takes over colours that older versions kept in the device's settings, for
    /// folders without a colour here. Returns how many were added.
    pub fn adopt_folder_colors(&mut self, old: &FolderColors) -> Result<usize> {
        let mut colors = self.folder_colors();
        let before = colors.len();
        for (path, color) in folder_colors::cleaned(old) {
            colors.entry(path).or_insert(color);
        }
        let added = colors.len() - before;
        if added > 0 {
            folder_colors::save(&self.root, &colors)?;
        }
        Ok(added)
    }

    // -- folders hidden from All Notes (see crate::hidden_folders) -------------

    pub fn hidden_folders(&self) -> HiddenFolders {
        hidden_folders::load(&self.root)
    }

    /// Hides a folder's notes from All Notes, or shows them again.
    pub fn set_folder_hidden(&mut self, path: &str, hidden: bool) -> Result<()> {
        let path = folder_setting_path(path)?;
        let mut list = self.hidden_folders();
        if hidden && !list.contains(&path) && list.len() >= folder_colors::MAX_ENTRIES {
            return Err(Error::Invalid(format!(
                "You can hide at most {} folders.",
                folder_colors::MAX_ENTRIES
            )));
        }
        let changed = if hidden {
            list.insert(path)
        } else {
            list.remove(&path)
        };
        if changed {
            hidden_folders::save(&self.root, &list)?;
        }
        Ok(())
    }

    /// Replaces the whole list (sync).
    pub fn set_hidden_folders(&mut self, list: &HiddenFolders) -> Result<()> {
        hidden_folders::save(&self.root, &hidden_folders::cleaned(list))
    }

    /// After a folder was moved (`new` = `Some`) or removed: its colour and
    /// "hidden" go with it. A setting that can't be saved isn't worth failing
    /// the folder change for.
    fn folder_colors_follow(&mut self, old: &str, new: Option<&str>) {
        let hidden = self.hidden_folders();
        let mut next_hidden = hidden_folders::moved(&hidden, old, new);
        if new.is_none() {
            next_hidden.extend(hidden.iter().filter(|p| self.folders.contains(*p)).cloned());
        }
        if next_hidden != hidden {
            let _ = hidden_folders::save(&self.root, &next_hidden);
        }
        let colors = self.folder_colors();
        let mut next = folder_colors::moved(&colors, old, new);
        if new.is_none() {
            // Folders that couldn't be removed (other files in them) keep theirs.
            for (path, color) in &colors {
                if self.folders.contains(path) {
                    next.entry(path.clone()).or_insert_with(|| color.clone());
                }
            }
        }
        if next != colors {
            let _ = folder_colors::save(&self.root, &next);
        }
    }

    fn relocate_folder(&mut self, old: &str, new: &str) -> Result<()> {
        if !self.abs(old).is_dir() {
            return Err(Error::NotFound(format!("folder {old}")));
        }
        rename_with_retry(&self.abs(old), &self.abs(new))?;
        self.folder_colors_follow(old, Some(new));
        let prefix = format!("{old}/");
        let remap = |p: &str| -> Option<String> {
            if p == old {
                Some(new.to_string())
            } else {
                p.strip_prefix(&prefix).map(|rest| format!("{new}/{rest}"))
            }
        };
        self.folders = self
            .folders
            .iter()
            .map(|f| remap(f).unwrap_or_else(|| f.clone()))
            .collect();
        if let Some(parent) = Some(dir_of(new)).filter(|p| !p.is_empty()) {
            let parent = parent.to_string();
            self.ensure_folder(&parent)?;
        }
        self.index.set_folders(&self.folders())?;

        let depth_change = depth(old) != depth(new);
        let affected: Vec<NoteMeta> = self
            .notes
            .values()
            .filter(|m| remap(&m.folder).is_some())
            .cloned()
            .collect();
        self.index.begin()?;
        let result = (|| -> Result<()> {
            for m in affected {
                let new_folder = remap(&m.folder).expect("filtered");
                if m.deleted.is_some() {
                    // In the trash: only the "restore to" folder changes.
                    self.update_front_matter(&m.id, |fm| fm.folder = Some(new_folder))?;
                    continue;
                }
                let new_path = remap(&m.path).unwrap_or_else(|| m.path.clone());
                let moved = NoteMeta {
                    path: new_path.clone(),
                    folder: new_folder,
                    ..m.clone()
                };
                // (A file that can't be read keeps its links as they are.)
                if depth_change && let Ok(parsed) = self.load_parsed(&moved) {
                    let body = rewrite_attachment_links(
                        &parsed.body,
                        depth(&m.folder),
                        depth(&moved.folder),
                    );
                    if body != parsed.body {
                        self.notes.insert(m.id.clone(), moved);
                        self.write_note(&m.id, &new_path, &parsed.fm, &parsed.lead, &body)?;
                        continue;
                    }
                }
                let abs = self.abs(&new_path);
                let (mtime, size) = fs::metadata(&abs)
                    .map(|md| (mtime_ms(&md), md.len()))
                    .unwrap_or((m.mtime, m.size));
                let moved = NoteMeta {
                    mtime,
                    size,
                    ..moved
                };
                self.index.update_meta(&moved)?;
                self.notes.insert(m.id.clone(), moved);
            }
            Ok(())
        })();
        self.index.commit()?;
        result
    }

    /// Moves every note in the folder (and its subfolders) to Recently Deleted,
    /// then removes the folder if nothing else is left in it.
    pub fn delete_folder(&mut self, path: &str) -> Result<Vec<String>> {
        let path = clean_folder(path);
        if path.is_empty() {
            return Err(Error::Invalid("can't delete the top-level folder".into()));
        }
        let prefix = format!("{path}/");
        let ids: Vec<String> = self
            .notes
            .values()
            .filter(|m| m.deleted.is_none() && (m.folder == path || m.folder.starts_with(&prefix)))
            .map(|m| m.id.clone())
            .collect();
        for id in &ids {
            self.trash(id)?;
        }
        remove_empty_dirs(&self.abs(&path));
        let root = self.root.clone();
        self.folders
            .retain(|f| !(f == &path || f.starts_with(&prefix)) || root.join(f).is_dir());
        self.index.set_folders(&self.folders())?;
        self.folder_colors_follow(&path, None);
        Ok(ids)
    }

    // -- attachments ---------------------------------------------------------

    /// Saves an image/file into `_attachments` and returns the relative link to
    /// use inside the note (e.g. `../_attachments/01J….png`). For a locked note
    /// the file is stored encrypted (`01j….locked`) and the link carries its
    /// key (see crate::lock): it only ever goes into the note's encrypted text.
    pub fn save_attachment(&mut self, note_id: &str, bytes: &[u8], ext: &str) -> Result<String> {
        let meta = self.meta(note_id)?;
        let note_depth = depth(dir_of(&meta.path));
        let ext = lock::clean_ext(ext);
        if meta.locked {
            let name = lock::new_file_name();
            let (data, key) = lock::seal_file(&name, &ext, "", bytes)?;
            atomic_write(&self.abs(&join(ATTACHMENTS_DIR, &name)), &data)?;
            return Ok(lock::file_link(note_depth, &name, &key));
        }
        let name = format!(
            "{}.{ext}",
            ulid::Ulid::generate().to_string().to_lowercase()
        );
        atomic_write(&self.abs(&join(ATTACHMENTS_DIR, &name)), bytes)?;
        Ok(format!(
            "{}{ATTACHMENTS_DIR}/{name}",
            "../".repeat(note_depth)
        ))
    }

    /// Attachment names for sync: the files in `_attachments`, plus the plain
    /// files removed when a locked note got an encrypted copy of them
    /// ("retired"), so sync never downloads them again.
    pub fn list_attachments(&mut self) -> Result<Vec<String>> {
        let mut names: BTreeSet<String> = self.retired_set().clone();
        let dir = self.abs(ATTACHMENTS_DIR);
        if dir.is_dir() {
            for e in fs::read_dir(dir)? {
                let e = e?;
                let name = e.file_name().to_string_lossy().into_owned();
                if e.file_type()?.is_file() && !name.starts_with('.') {
                    names.insert(name);
                }
            }
        }
        Ok(names.into_iter().collect())
    }

    pub fn read_attachment(&self, name: &str) -> Result<Vec<u8>> {
        Ok(fs::read(self.abs(&join(
            ATTACHMENTS_DIR,
            &safe_attachment_name(name)?,
        )))?)
    }

    /// Writes an attachment (from sync). Refuses retired names: their plain
    /// copy was removed on purpose.
    pub fn write_attachment(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        let name = safe_attachment_name(name)?;
        if self.retired_set().contains(&name) {
            return Err(Error::Invalid(format!(
                "{name} was replaced by an encrypted copy"
            )));
        }
        atomic_write(&self.abs(&join(ATTACHMENTS_DIR, &name)), bytes)?;
        Ok(())
    }

    /// Decrypts the locked file `name` in `_attachments` with the key from its link.
    pub fn open_locked_file(&self, name: &str, key: &lock::FileKey) -> Result<lock::OpenedFile> {
        let name = safe_attachment_name(name)?;
        let bytes = fs::read(self.abs(&join(ATTACHMENTS_DIR, &name))).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound("That file isn't there any more.".into())
            } else {
                e.into()
            }
        })?;
        lock::open_file(&name, key, &bytes)
    }

    /// Is there a plain attachment called `name` on this device?
    pub fn has_attachment(&self, name: &str) -> bool {
        safe_attachment_name(name).is_ok_and(|n| self.abs(&join(ATTACHMENTS_DIR, &n)).is_file())
    }

    fn retired_path(&self) -> PathBuf {
        self.abs(&join(ATTACHMENTS_DIR, ".retired"))
    }

    fn retired_set(&mut self) -> &BTreeSet<String> {
        if self.retired.is_none() {
            let set = fs::read_to_string(self.retired_path())
                .map(|t| {
                    t.lines()
                        .map(str::trim)
                        .filter(|l| safe_attachment_name(l).is_ok())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            self.retired = Some(set);
        }
        self.retired.as_ref().expect("loaded")
    }

    fn save_retired(&mut self, set: BTreeSet<String>) {
        let text: String = set.iter().map(|n| format!("{n}\n")).collect();
        // Best effort: if it can't be saved, sync may bring a plain copy back.
        let _ = atomic_write(&self.retired_path(), text.as_bytes());
        self.retired = Some(set);
    }

    /// Removes plain attachments that locked notes now have encrypted copies
    /// of, and remembers them so sync doesn't bring them back.
    fn retire(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let mut set = self.retired_set().clone();
        for n in names {
            let Ok(n) = safe_attachment_name(n) else {
                continue;
            };
            match fs::remove_file(self.abs(&join(ATTACHMENTS_DIR, &n))) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => continue,
            }
            set.insert(n);
        }
        self.save_retired(set);
    }

    /// Lets sync bring back retired attachments a plain note links again (a
    /// plain note from another device, a restored version, a pasted link).
    fn unretire(&mut self, names: &[String]) {
        let set = self.retired_set();
        if !names.iter().any(|n| set.contains(n)) {
            return;
        }
        let mut set = set.clone();
        for n in names {
            set.remove(n);
        }
        self.save_retired(set);
    }

    /// [`Library::unretire`] for the files a note just written or scanned
    /// links, if it is a plain note. Cheap when nothing is retired.
    fn unretire_linked(&mut self, path: &str, fm: &FrontMatter, body: &str) {
        if fm.locked || !body.contains(ATTACHMENTS_DIR) || self.retired_set().is_empty() {
            return;
        }
        let names: Vec<String> = attachment_links(dir_of(path), body)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        self.unretire(&names);
    }

    // -- sync primitives -------------------------------------------------------

    /// Creates or replaces a note from complete file text (front matter must
    /// contain an id). `path_hint` is the path the note has elsewhere; it
    /// decides the folder. The text is written exactly as given.
    pub fn write_raw(&mut self, path_hint: &str, text: &str) -> Result<NoteMeta> {
        // Bigger files aren't notes (the scan skips them too).
        if text.len() as u64 > MAX_NOTE_BYTES {
            return Err(Error::Invalid("note is bigger than 10 MB".into()));
        }
        let parsed = note::parse(text);
        let id = parsed
            .fm
            .id
            .clone()
            .ok_or_else(|| Error::Invalid("note has no id".into()))?;
        let current = self.notes.get(&id).cloned();
        let dir = if parsed.fm.deleted.is_some() {
            TRASH_DIR.to_string()
        } else {
            let hinted = dir_of(path_hint);
            if hinted == TRASH_DIR || hinted.starts_with(&format!("{TRASH_DIR}/")) {
                String::new()
            } else {
                clean_folder(hinted)
            }
        };
        if dir != TRASH_DIR {
            self.ensure_folder(&dir)?;
        }
        let title = lock::title_of(&parsed.fm, &parsed.body);
        let cur_path = current.as_ref().map(|m| m.path.as_str());
        if let Some(cur) = cur_path {
            // Sync is about to replace this text: keep it in history.
            let old = read_note_text(&self.abs(cur)).ok();
            self.history_before(&id, cur, old.as_deref(), Some(text), Reason::Sync);
        }
        let path = self.choose_path(&dir, &title, cur_path);
        if let Some(cur) = cur_path
            && self.abs(cur).exists()
        {
            self.move_file(cur, &path)?;
        }
        self.write_text(&id, &path, &parsed.fm, &parsed.body, text)
    }

    /// Makes sure a (possibly empty) folder exists.
    pub fn ensure_folder_path(&mut self, folder: &str) -> Result<String> {
        let folder = clean_folder(folder);
        self.ensure_folder(&folder)?;
        Ok(folder)
    }

    // -- locked notes (see crate::lock) -----------------------------------------

    /// Is any note (Recently Deleted included) locked?
    pub fn has_locked_notes(&self) -> bool {
        self.notes.values().any(|m| m.locked)
    }

    /// A locked note's file, parsed, with its payload.
    fn locked_parts(&self, id: &str) -> Result<(NoteMeta, note::ParsedNote, lock::LockedBody)> {
        let meta = self.meta(id)?.clone();
        let parsed = note::parse(&fs::read_to_string(self.abs(&meta.path))?);
        if !parsed.fm.locked {
            return Err(Error::Invalid("This note isn't locked.".into()));
        }
        let locked = lock::parse_body(&parsed.body)?;
        Ok((meta, parsed, locked))
    }

    /// Which key a locked note needs, so the (slow) key derivation can run
    /// before taking the library lock.
    pub fn locked_key_info(&self, id: &str) -> Result<KeyInfo> {
        Ok(self.locked_parts(id)?.2.sealed.key)
    }

    /// The distinct keys locked notes use (damaged files are left out).
    pub fn locked_key_infos(&self) -> Vec<KeyInfo> {
        let mut out: Vec<KeyInfo> = Vec::new();
        for m in self.notes.values().filter(|m| m.locked) {
            if let Ok((_, _, l)) = self.locked_parts(&m.id)
                && !out.contains(&l.sealed.key)
            {
                out.push(l.sealed.key);
            }
        }
        out
    }

    /// Decrypts a locked note: its text with attachment links for the note's folder.
    fn unseal(
        &self,
        meta: &NoteMeta,
        fm: &FrontMatter,
        locked: &lock::LockedBody,
        key: &LockKey,
    ) -> Result<lock::Opened> {
        let mut o = lock::open_body(key, locked, fm)?;
        o.text = rewrite_attachment_links(&o.text, 0, depth(dir_of(&meta.path)));
        Ok(o)
    }

    /// The locked body for `plain` (the editor's text for a note at `path`),
    /// bound to note `bind`, with the short readable title (see crate::lock).
    fn seal_body(&self, bind: &str, path: &str, plain: &str, key: &LockKey) -> Result<String> {
        // Links are stored as seen from the top level (see crate::lock).
        let canonical = rewrite_attachment_links(plain, depth(dir_of(path)), 0);
        let visible = lock::visible_title(plain);
        let sealed = lock::seal(key, bind, &visible, &canonical)?;
        Ok(lock::build_body(&visible, &sealed))
    }

    /// The path a note should have for `title`, keeping notes in Recently Deleted where they are.
    fn path_for_title(&self, meta: &NoteMeta, title: &str) -> String {
        if meta.deleted.is_some() {
            meta.path.clone()
        } else {
            self.choose_path(dir_of(&meta.path), title, Some(&meta.path))
        }
    }

    /// Which of `names` (plain files in `_attachments`) a note other than
    /// `except` links. Locked notes are decrypted to look; if one can't be
    /// (another password, damaged), every name counts as linked.
    fn attachments_linked_elsewhere(
        &self,
        names: &BTreeSet<String>,
        except: &str,
        keys: &mut dyn KeySource,
    ) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        let others: Vec<NoteMeta> = self
            .notes
            .values()
            .filter(|m| m.id != except)
            .filter(|m| m.locked || m.flags & (note::HAS_IMAGE | note::HAS_ATTACHMENT) != 0)
            .cloned()
            .collect();
        for m in others {
            if used.len() == names.len() {
                break;
            }
            let Ok(text) = fs::read_to_string(self.abs(&m.path)) else {
                continue;
            };
            let parsed = note::parse(&text);
            let (body, dir) = if parsed.fm.locked {
                let plain = lock::parse_body(&parsed.body).ok().and_then(|l| {
                    let key = keys.key_for(&l.sealed.key).ok()?;
                    lock::open(&key, &l.sealed).ok()
                });
                match plain {
                    // Links inside are written as seen from the top level.
                    Some(t) => (t, String::new()),
                    None => return names.clone(),
                }
            } else {
                (parsed.body, dir_of(&m.path).to_string())
            };
            for (name, _) in attachment_links(&dir, &body) {
                if names.contains(&name) {
                    used.insert(name);
                }
            }
        }
        used
    }

    /// Encrypts the plain `_attachments` files that `text` (of note `id` at
    /// `path`) links, and returns the text linking the encrypted copies
    /// instead, plus the plain files no other note links: retire those once
    /// the note is written (see [`Library::retire`]).
    fn lock_attachments(
        &mut self,
        id: &str,
        path: &str,
        text: &str,
        keys: &mut dyn KeySource,
    ) -> Result<(String, Vec<String>)> {
        let dir = dir_of(path).to_string();
        let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, dest) in attachment_links(&dir, text) {
            by_name.entry(name).or_default().push(dest);
        }
        let mut missing = Vec::new();
        by_name.retain(
            |name, _| match fs::metadata(self.abs(&join(ATTACHMENTS_DIR, name))) {
                Ok(md) if md.is_file() => md.len() <= MAX_LOCKED_FILE,
                _ => {
                    missing.push(name.clone());
                    false
                }
            },
        );
        // A retired file this note links after all comes back through sync
        // (and is encrypted the next time the note is opened).
        self.unretire(&missing);
        if by_name.is_empty() {
            return Ok((text.to_string(), Vec::new()));
        }
        let names: BTreeSet<String> = by_name.keys().cloned().collect();
        let used = self.attachments_linked_elsewhere(&names, id, keys);
        let mut out = text.to_string();
        let mut retire = Vec::new();
        for (name, dests) in by_name {
            let bytes = self.read_attachment(&name)?;
            let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
            let in_use = used.contains(&name);
            let new = lock::new_file_name();
            let (data, key) = lock::seal_file(&new, ext, if in_use { "" } else { &name }, &bytes)?;
            atomic_write(&self.abs(&join(ATTACHMENTS_DIR, &new)), &data)?;
            let link = lock::file_link(depth(&dir), &new, &key);
            for dest in dests {
                out = replace_link_dest(&out, &dest, &link);
            }
            if !in_use {
                retire.push(name);
            }
        }
        Ok((out, retire))
    }

    /// Turns the locked files `text` (of a note at `path`) links back into
    /// plain files (new names; the locked ones stay for copies and history)
    /// and returns the text linking them. Refuses while a file hasn't arrived
    /// yet, so no key is ever left in plain text with its file still to come.
    fn unlock_attachments(&mut self, path: &str, text: &str) -> Result<String> {
        let d = depth(dir_of(path));
        let mut out = text.to_string();
        let mut done = HashSet::new();
        for dest in csvtext::link_destinations(text) {
            if !done.insert(dest.clone()) {
                continue;
            }
            let Some((name, key)) = lock::parse_file_link(&dest) else {
                continue;
            };
            let link = match self.open_locked_file(&name, &key) {
                Ok(file) => {
                    let new = format!(
                        "{}.{}",
                        ulid::Ulid::generate().to_string().to_lowercase(),
                        file.ext
                    );
                    atomic_write(&self.abs(&join(ATTACHMENTS_DIR, &new)), &file.data)?;
                    format!("{}{ATTACHMENTS_DIR}/{new}", "../".repeat(d))
                }
                Err(Error::NotFound(_)) => {
                    return Err(Error::Invalid(
                        "A picture or file in this note hasn't arrived on this device yet. \
                         Let sync finish, then try again."
                            .into(),
                    ));
                }
                // Damaged: it can't be opened either way; the link loses its key.
                Err(_) => format!("{}{ATTACHMENTS_DIR}/{name}", "../".repeat(d)),
            };
            out = replace_link_dest(&out, &dest, &link);
        }
        Ok(out)
    }

    /// The readable notice for a payload made for note `other`.
    fn foreign_notice(&self, other: &str) -> String {
        match self.get(other).filter(|m| !m.title.is_empty()) {
            Some(m) => format!(
                "This note holds a copy of the locked note \u{201c}{}\u{201d}. If you didn't copy it, \
                 the file may have been changed outside Notter.",
                m.title
            ),
            None => "This note holds the locked text of another note. If you didn't copy it, \
                     the file may have been changed outside Notter."
                .into(),
        }
    }

    /// Locks a note with the session's key. Only a short title stays
    /// readable; the pictures and files it links are encrypted too (plain
    /// copies no other note links are removed).
    pub fn lock_note(&mut self, id: &str, keys: &mut dyn KeySource) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        let parsed = note::parse(&fs::read_to_string(self.abs(&meta.path))?);
        if meta.locked || parsed.fm.locked {
            return Ok(meta);
        }
        let key = keys.sealing_key()?;
        let (text, retire) = self.lock_attachments(id, &meta.path, &parsed.body, keys)?;
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        fm.locked = true;
        lock::set_held(&mut fm, false);
        lock::clear_copy(&mut fm);
        let body = self.seal_body(id, &meta.path, &text, &key)?;
        let path = self.path_for_title(&meta, &lock::title_of(&fm, &body));
        self.move_file(&meta.path, &path)?;
        let meta = self.write_note(id, &path, &fm, &parsed.lead, &body)?;
        // No readable copy of a locked note stays behind in history.
        self.history_locked(id);
        self.retire(&retire);
        Ok(meta)
    }

    /// Decrypts a locked note for the editor (`body` is the plain Markdown).
    /// `warning` is set when its encrypted part was made for another note.
    pub fn read_locked(&self, id: &str, keys: &mut dyn KeySource) -> Result<NoteDoc> {
        let (meta, parsed, locked) = self.locked_parts(id)?;
        let key = keys.key_for(&locked.sealed.key)?;
        let opened = self.unseal(&meta, &parsed.fm, &locked, &key)?;
        Ok(NoteDoc {
            dir: self.abs(dir_of(&meta.path)).to_string_lossy().into_owned(),
            warning: opened.foreign.as_deref().map(|o| self.foreign_notice(o)),
            meta,
            body: opened.text,
        })
    }

    /// Brings a locked note up to date when it is opened: plain pictures and
    /// files it still links (notes locked by Notter 0.4–0.5) are encrypted,
    /// and an old-format note whose readable line shows more than a short
    /// title is written in the current format. Returns true if it wrote anything.
    pub fn upgrade_locked(&mut self, id: &str, keys: &mut dyn KeySource) -> Result<bool> {
        let (meta, parsed, locked) = self.locked_parts(id)?;
        let key = keys.key_for(&locked.sealed.key)?;
        let opened = self.unseal(&meta, &parsed.fm, &locked, &key)?;
        let has_plain = !attachment_links(dir_of(&meta.path), &opened.text).is_empty();
        if !opened.outdated && !has_plain {
            return Ok(false);
        }
        let (text, retire) = self.lock_attachments(id, &meta.path, &opened.text, keys)?;
        if text == opened.text && !opened.outdated {
            return Ok(false);
        }
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        // A payload made for another note keeps saying so until it's saved.
        let bind = match &opened.foreign {
            Some(_) => locked.sealed.note_id.clone(),
            None => {
                lock::clear_copy(&mut fm);
                id.to_string()
            }
        };
        let body = self.seal_body(&bind, &meta.path, &text, &key)?;
        let path = self.path_for_title(&meta, &lock::title_of(&fm, &body));
        self.move_file(&meta.path, &path)?;
        self.write_note(id, &path, &fm, &parsed.lead, &body)?;
        self.retire(&retire);
        Ok(true)
    }

    /// Saves the editor's text of a locked note: encrypted again (new nonce)
    /// with the key the note already uses, so saving never changes which
    /// password a note needs. Renames the file when the title changed.
    ///
    /// If the note isn't locked any more (its lock was removed on another
    /// device, or someone replaced the file) the text is never saved in plain
    /// form: it goes into a new locked note instead ([`Library::save_as_locked_copy`]),
    /// which is returned (its id differs).
    pub fn save_locked(
        &mut self,
        id: &str,
        plain: &str,
        keys: &mut dyn KeySource,
    ) -> Result<NoteMeta> {
        let meta = self.meta(id)?.clone();
        let locked_now =
            fs::read_to_string(self.abs(&meta.path)).is_ok_and(|t| note::parse(&t).fm.locked);
        if !locked_now {
            return self.save_as_locked_copy(id, plain, keys);
        }
        let (meta, parsed, locked) = self.locked_parts(id)?;
        let key = keys.key_for(&locked.sealed.key)?;
        let old = fs::read_to_string(self.abs(&meta.path)).ok();
        match self.unseal(&meta, &parsed.fm, &locked, &key) {
            Ok(current) if current.text == plain => return Ok(meta),
            // Damaged on disk: the editor's text is the best copy left.
            Ok(_) | Err(Error::Invalid(_)) => {}
            Err(e) => return Err(e),
        }
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        fm.updated = Some(now_secs_ms().max(fm.updated.unwrap_or(0)));
        // From now on the payload is bound to this note's own id.
        lock::clear_copy(&mut fm);
        let body = self.seal_body(id, &meta.path, plain, &key)?;
        let path = self.path_for_title(&meta, &lock::title_of(&fm, &body));
        self.move_file(&meta.path, &path)?;
        self.write_edit(id, &path, &fm, &parsed.lead, &body, old.as_deref())
    }

    /// Saves `plain`, the editor's text of note `id`, as a new locked note
    /// next to it ("Title (locked copy)"), with the session's key: used when
    /// the note's lock state changed underneath the editor (unlocked or
    /// locked on another device), so the text is never saved in a state the
    /// editor didn't load it in. Plain files it links get encrypted copies.
    pub fn save_as_locked_copy(
        &mut self,
        id: &str,
        plain: &str,
        keys: &mut dyn KeySource,
    ) -> Result<NoteMeta> {
        let key = keys.sealing_key()?;
        let meta = self.meta(id)?.clone();
        let dir = if meta.deleted.is_some() {
            clean_folder(&meta.folder)
        } else {
            dir_of(&meta.path).to_string()
        };
        self.ensure_folder(&dir)?;
        let new_id = ulid::Ulid::generate().to_string();
        let here = join(&dir, "x.md");
        let text = rewrite_attachment_links(
            &lock::with_title_suffix(plain, "(locked copy)"),
            depth(dir_of(&meta.path)),
            depth(&dir),
        );
        let (text, retire) = self.lock_attachments(&new_id, &here, &text, keys)?;
        let now = now_secs_ms();
        let fm = FrontMatter {
            id: Some(new_id.clone()),
            created: Some(now),
            updated: Some(now),
            locked: true,
            ..Default::default()
        };
        let body = self.seal_body(&new_id, &here, &text, &key)?;
        let path = self.choose_path(&dir, &lock::title_of(&fm, &body), None);
        let m = self.write_note(&new_id, &path, &fm, "", &body)?;
        self.retire(&retire);
        Ok(m)
    }

    /// Turns a locked note back into a normal one; its locked pictures and
    /// files become plain files again.
    pub fn remove_lock(&mut self, id: &str, keys: &mut dyn KeySource) -> Result<NoteMeta> {
        let (meta, parsed, locked) = self.locked_parts(id)?;
        let key = keys.key_for(&locked.sealed.key)?;
        let opened = self.unseal(&meta, &parsed.fm, &locked, &key)?;
        let plain = self.unlock_attachments(&meta.path, &opened.text)?;
        let mut fm = parsed.fm;
        fm.id = Some(id.to_string());
        fm.locked = false;
        lock::clear_copy(&mut fm);
        let path = self.path_for_title(&meta, &note::derive_title(&plain));
        self.move_file(&meta.path, &path)?;
        self.write_note(id, &path, &fm, &parsed.lead, &plain)
    }

    /// Plain conflict copies held back from sync until they can be locked
    /// (see [`lock::hold_copy`]).
    pub fn held_notes(&self) -> Vec<String> {
        self.notes
            .values()
            .filter(|m| m.held())
            .map(|m| m.id.clone())
            .collect()
    }

    /// Locks every held conflict copy (the session is unlocked); they sync
    /// from then on.
    pub fn lock_held(&mut self, keys: &mut dyn KeySource) -> Result<Vec<NoteMeta>> {
        let mut out = Vec::new();
        for id in self.held_notes() {
            out.push(self.lock_note(&id, keys)?);
        }
        Ok(out)
    }

    /// A plain attachment that a locked file replaced on another device
    /// ([`lock::OpenedFile::replaces`]): removed here too if no note links it.
    pub fn retire_if_unused(&mut self, name: &str, keys: &mut dyn KeySource) -> bool {
        if lock::is_locked_file(name) || !self.has_attachment(name) {
            return false;
        }
        let names = BTreeSet::from([name.to_string()]);
        if !self
            .attachments_linked_elsewhere(&names, "", keys)
            .is_empty()
        {
            return false;
        }
        self.retire(&[name.to_string()]);
        true
    }

    /// Password change: encrypts every locked note that `old` can open with
    /// `new` instead (`updated` isn't changed). Notes `old` can't open
    /// (another password, or damaged) are left alone and listed in `skipped`.
    /// Pictures and files need nothing: their keys are in the note's text.
    pub fn reencrypt_locked(
        &mut self,
        old: &mut dyn KeySource,
        new: &LockKey,
    ) -> Result<Reencrypted> {
        let mut ids: Vec<String> = self
            .notes
            .values()
            .filter(|m| m.locked)
            .map(|m| m.id.clone())
            .collect();
        ids.sort();
        let mut out = Reencrypted::default();
        self.index.begin()?;
        let result = (|| -> Result<()> {
            for id in ids {
                let Ok((meta, parsed, locked)) = self.locked_parts(&id) else {
                    out.skipped.push(id);
                    continue;
                };
                if locked.sealed.key == new.info() {
                    continue;
                }
                let key = match old.key_for(&locked.sealed.key) {
                    Ok(k) => k,
                    Err(Error::Auth(_) | Error::Invalid(_)) => {
                        out.skipped.push(id);
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                let Ok(opened) = lock::open_body(&key, &locked, &parsed.fm) else {
                    out.skipped.push(id);
                    continue;
                };
                let mut fm = parsed.fm.clone();
                let bind = match &opened.foreign {
                    Some(_) => locked.sealed.note_id.clone(),
                    None => {
                        lock::clear_copy(&mut fm);
                        id.clone()
                    }
                };
                // `opened.text` has its links as stored (from the top level).
                let visible = lock::visible_title(&opened.text);
                let sealed = lock::seal(new, &bind, &visible, &opened.text)?;
                let body = lock::build_body(&visible, &sealed);
                let path = self.path_for_title(&meta, &lock::title_of(&fm, &body));
                self.move_file(&meta.path, &path)?;
                self.write_note(&id, &path, &fm, &parsed.lead, &body)?;
                out.reencrypted += 1;
            }
            Ok(())
        })();
        self.index.commit()?;
        result.map(|()| out)
    }
}

/// Largest plain file a locked note gets an encrypted copy of (bigger ones
/// stay as they are: encrypting needs the whole file in memory).
const MAX_LOCKED_FILE: u64 = 200 * 1024 * 1024;

/// The plain files in `_attachments` that `text` (of a note in folder `dir`)
/// links: (file name, link destination as written). Links to locked files
/// are left out.
fn attachment_links(dir: &str, text: &str) -> Vec<(String, String)> {
    if !text.contains(ATTACHMENTS_DIR) {
        return Vec::new();
    }
    let prefix = format!("{ATTACHMENTS_DIR}/");
    csvtext::link_destinations(text)
        .into_iter()
        .filter_map(|dest| {
            let target = csvtext::resolve(dir, &dest)?;
            let name = target.strip_prefix(&prefix)?;
            (!name.contains('/')
                && !lock::is_locked_file(name)
                && safe_attachment_name(name).is_ok())
            .then(|| (name.to_string(), dest))
        })
        .collect()
}

/// Replaces the link destination `old` (as written, maybe in `<…>`) with `new`.
fn replace_link_dest(text: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len() + new.len());
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let (before, after) = rest.split_at(at + 2);
        out.push_str(before);
        let (open, inner) = match after.strip_prefix('<') {
            Some(i) => ("<", i),
            None => ("", after),
        };
        let ends_right = inner
            .strip_prefix(old)
            .is_some_and(|r| r.is_empty() || r.starts_with([')', ' ', '\t', '>', '"', '\'']));
        if ends_right {
            out.push_str(open);
            out.push_str(new);
            rest = &inner[old.len()..];
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// One part of a path inside the notes folder, made unable to leave it: ".."
/// and, on Windows, a drive ("C:x") or a `\\` would otherwise lead elsewhere.
/// Real paths never have these (names are made safe before they become paths).
fn inside_part(part: &str) -> std::borrow::Cow<'_, str> {
    let bad = |c: char| c == '\0' || (cfg!(windows) && (c == ':' || c == '\\'));
    if part == ".." {
        "_".into()
    } else if part.contains(bad) {
        part.replace(bad, "_").into()
    } else {
        part.into()
    }
}

/// An attachment name from sync or the app: a plain file name in `_attachments`.
fn safe_attachment_name(name: &str) -> Result<String> {
    let device = crate::names::is_windows_device_name(name);
    // On Windows a ":" makes a drive ("C:evil.dll" is written outside the notes
    // folder) or a hidden stream, and names like "nul" are devices.
    let windows_ok =
        !cfg!(windows) || (!name.contains(':') && !device && !name.ends_with([' ', '.']));
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && windows_ok
        && name.len() <= 200;
    if ok {
        Ok(name.to_string())
    } else {
        Err(Error::Invalid(format!("bad attachment name {name:?}")))
    }
}

/// A real folder: not a symbolic link or (Windows) a junction to somewhere else.
fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|md| md.is_dir() && !md.file_type().is_symlink())
}

/// Removes `dir` and its subfolders if they contain no files. Never follows a
/// link (symbolic link, Windows junction) to another folder: a link counts as
/// a file, so the folder holding it stays.
fn remove_empty_dirs(dir: &Path) -> bool {
    if !is_real_dir(dir) {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut empty = true;
    for e in entries.flatten() {
        // `file_type` doesn't follow links (a junction is a link on Windows).
        let real_dir = e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink());
        if real_dir {
            empty &= remove_empty_dirs(&e.path());
        } else {
            empty = false;
        }
    }
    empty && fs::remove_dir(dir).is_ok()
}

#[cfg(test)]
mod copy_title_tests {
    use super::{copy_title, inside_part, safe_attachment_name};

    #[test]
    fn adds_copy_to_the_title_line() {
        assert_eq!(
            copy_title("# Shopping\n\n- milk\n"),
            "# Shopping (copy)\n\n- milk\n"
        );
        assert_eq!(copy_title("\n\nPlan  \nmore"), "\n\nPlan (copy)\nmore");
        assert_eq!(copy_title("- [ ] Call mum"), "- [ ] Call mum (copy)");
        assert_eq!(copy_title(""), "");
        assert_eq!(
            copy_title("| a | b |\n|---|---|\n"),
            "| a | b |\n|---|---|\n"
        );
        assert_eq!(copy_title("```\ncode\n```"), "```\ncode\n```");
    }

    #[test]
    fn paths_stay_inside_the_notes_folder() {
        assert_eq!(inside_part(".."), "_");
        assert_eq!(inside_part("a\0b"), "a_b");
        assert_eq!(inside_part("Work"), "Work");
        assert!(safe_attachment_name("01j.png").is_ok());
        for bad in ["", ".x", "../x", "a/b", "a\\b", "a\nb", "a\0b"] {
            assert!(safe_attachment_name(bad).is_err(), "{bad:?}");
        }
        // On Windows a drive or a device name would be written elsewhere.
        if cfg!(windows) {
            for bad in [
                "C:evil.dll",
                "D:x.bat",
                "a.pdf:stream",
                "nul.png",
                "COM1.txt",
                "x.png.",
            ] {
                assert!(safe_attachment_name(bad).is_err(), "{bad:?}");
            }
            assert_eq!(inside_part("C:evil.dll"), "C_evil.dll");
        }
    }
}
