//! Sync between devices through S3-compatible storage (Cloudflare R2, …) or
//! WebDAV, with no server of our own.
//!
//! # Remote layout
//!
//! Plain mode (default) mirrors the notes folder so the bucket stays readable:
//!
//! ```text
//! Work/Plan.md               notes, exactly as on disk
//! .trash/Old.md              Recently Deleted
//! _attachments/01j….png      attachments (immutable)
//! .notter/manifest.json      index: id -> path, hash, version vector, …  (written last)
//! ```
//!
//! With end-to-end encryption on, nothing readable is left: notes live at
//! `.notter/e/<id>`, attachments at `.notter/a/<blake3(name)>`, the manifest at
//! `.notter/manifest.enc`, and `.notter/crypto.json` holds the KDF salt. Since
//! 0.6 each note object also carries (inside the encryption) its version
//! vector and folder, so the storage can't serve an old copy as if it were
//! new: an object that differs from the (encrypted) manifest is only taken
//! when it says it's newer than the manifest entry (see [`resolve`]).
//!
//! # Safety stops
//!
//! * Downloads are size-capped (index 64 MB, notes 10 MB, attachments 200 MB).
//! * When one sync would delete many notes here (see [`too_many_deletions`]),
//!   those deletions wait for the user's answer ([`SyncReport::question`],
//!   [`SyncEngine::answer_deletions`]); everything else syncs as usual.
//! * A note permanently deleted elsewhere while still in use here goes to
//!   Recently Deleted here instead of being erased ([`state::Base::kept`]).
//!
//! # Algorithm (per sync)
//!
//! For every note id known locally, remotely or in the local "base" (the text
//! as of the last successful sync, kept in `state_dir`), local and remote are
//! compared with the base: only one side changed -> copy it over; both changed
//! -> 3-way merge (see [`merge`]); a merge that can't be done cleanly keeps
//! both versions (the device's own as "Title (conflict – Device – date)").
//! Uploads happen before the manifest is written (conditionally where the
//! backend supports it, retried up to 3 times), and the local state is saved
//! only after that, so an interrupted sync simply converges next time.

mod crypto;
mod manifest;
mod merge;
pub mod motw;
mod remote;
pub use remote::{http_download, http_get_bytes, http_get_text};
mod state;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::{StreamExt, stream};
use object_store::{ObjectStore, PutMode, UpdateVersion};
use serde::Serialize;

use crate::folder_colors;
use crate::hidden_folders;
use crate::library::{self, Library, rewrite_attachment_links};
use crate::names::{safe_name, strip_dedup_suffix};
use crate::note;
use crate::{ATTACHMENTS_DIR, Changes, Error, Result, TRASH_DIR};

use crypto::{Cipher, CryptoHeader};
use manifest::{
    ENCRYPTED_MANIFEST_VERSION, Entry, MANIFEST_VERSION, Manifest, PLAIN_MANIFEST_VERSION, Vv,
    VvOrd, vv_bump, vv_cmp, vv_join,
};
use merge::{Merged, Side, dir_of};
use remote::{Fetch, Remote};
use state::{Base, ManifestCache, Pending, StateStore};

const MANIFEST_KEY: &str = ".notter/manifest.json";
const MANIFEST_ENC_KEY: &str = ".notter/manifest.enc";
const CRYPTO_KEY: &str = ".notter/crypto.json";
const MAX_ATTEMPTS: usize = 3;
const PARALLEL: usize = 8;

// Download size limits, so a broken or hostile server can't fill the memory.
/// The index: ~250 bytes per note, so this is room for 200,000+ notes.
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;
/// A note (notes over 10 MB are never synced) plus room for the encryption.
const MAX_NOTE_OBJECT_BYTES: usize = library::MAX_NOTE_BYTES as usize + 64 * 1024;
/// An attachment: the same 200 MB the app opens elsewhere, plus the encryption.
const MAX_ATTACHMENT_BYTES: usize = 200 * 1024 * 1024 + 64 * 1024;
/// `crypto.json`, the connection test file.
const MAX_SMALL_BYTES: usize = 64 * 1024;

/// New end-to-end passphrases need at least this many characters. Storage
/// already encrypted with a shorter one (8 was the minimum before 0.6) keeps
/// working with it.
pub const MIN_NEW_PASSPHRASE_CHARS: usize = 12;
/// Objects that don't match the manifest are assumed to be mid-upload by
/// another device for this long before we stop waiting for it.
const IN_FLUX_MS: i64 = 60 * 60 * 1000;
/// Notes handled per lock acquisition, so the UI never waits long.
const LOCK_CHUNK: usize = 64;

const NEEDS_PASSPHRASE: &str = "This sync storage is end-to-end encrypted. Turn on encryption in the sync settings and enter its passphrase.";
const PLAIN_BUCKET: &str = "This sync storage already holds unencrypted notes. To use encryption, choose an empty bucket (or another prefix / folder).";
const SHORT_PASSPHRASE: &str = "Please choose a longer encryption passphrase: at least 12 characters for new encrypted sync storage. A few unrelated words work well, like \"maple river candle tuesday\".";

/// Where the notes are synced to.
#[derive(Clone)]
pub enum BackendConfig {
    /// S3-compatible storage. Cloudflare R2: endpoint `https://<accountid>.r2.cloudflarestorage.com`, region `auto`.
    S3 {
        endpoint: String,
        bucket: String,
        region: String,
        access_key: String,
        secret_key: String,
        /// Optional folder inside the bucket ("" = bucket root).
        prefix: String,
    },
    /// WebDAV folder (Nextcloud, a NAS, …) with basic auth.
    WebDav {
        url: String,
        username: String,
        password: String,
    },
    /// In-memory store (tests).
    Memory(Arc<object_store::memory::InMemory>),
    /// A local folder (tests, or a folder synced by other means).
    Local(PathBuf),
    /// Any other `object_store` backend. `conditional_writes`: whether it supports
    /// `PutMode::Create` / `PutMode::Update`.
    Custom {
        store: Arc<dyn ObjectStore>,
        conditional_writes: bool,
    },
}

impl std::fmt::Debug for BackendConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendConfig::S3 {
                endpoint,
                bucket,
                region,
                prefix,
                ..
            } => f
                .debug_struct("S3")
                .field("endpoint", endpoint)
                .field("bucket", bucket)
                .field("region", region)
                .field("prefix", prefix)
                .finish_non_exhaustive(),
            BackendConfig::WebDav { url, username, .. } => f
                .debug_struct("WebDav")
                .field("url", url)
                .field("username", username)
                .finish_non_exhaustive(),
            BackendConfig::Memory(_) => f.write_str("Memory"),
            BackendConfig::Local(p) => f.debug_tuple("Local").field(p).finish(),
            BackendConfig::Custom {
                conditional_writes, ..
            } => f
                .debug_struct("Custom")
                .field("conditional_writes", conditional_writes)
                .finish_non_exhaustive(),
        }
    }
}

#[derive(Clone)]
pub struct SyncConfig {
    pub backend: BackendConfig,
    /// Shown in conflict copies: "Title (conflict – Laptop – 2026-11-28)".
    pub device_name: String,
    /// `Some` = end-to-end encryption on.
    pub passphrase: Option<String>,
}

impl std::fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncConfig")
            .field("backend", &self.backend)
            .field("device_name", &self.device_name)
            .field("encrypted", &self.passphrase.is_some())
            .finish()
    }
}

/// What a sync did.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    /// Notes and attachments uploaded.
    pub uploaded: usize,
    /// Notes and attachments downloaded.
    pub downloaded: usize,
    /// Notes changed on both sides and merged cleanly.
    pub merged: usize,
    /// Titles of notes that couldn't be merged (both versions were kept).
    pub conflicts: Vec<String>,
    /// Local changes, for refreshing the UI.
    pub changes: Changes,
    /// Notes left for the next sync (edited during this one, or still being
    /// uploaded by another device).
    pub skipped: usize,
    /// Notes and attachments left out because the sync storage can't take
    /// their name (paths or titles; also counted in `skipped`).
    pub left_out: Vec<String>,
    /// Set when this sync would have deleted many notes here: those deletions
    /// wait until the user answers ([`SyncEngine::answer_deletions`]).
    pub question: Option<DeleteQuestion>,
}

/// "Sync wants to delete N notes": the deletions held back until the user
/// says "Delete them" or "Keep my notes".
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteQuestion {
    /// Identifies this exact set of notes (passed back with the answer).
    pub token: String,
    /// How many notes would be deleted (moved to Recently Deleted).
    pub count: usize,
    /// Of those, how many disappeared from the notes folder on this device
    /// (deleted outside the app); the others were deleted on other devices.
    pub from_here: usize,
    /// A few of their titles, for the message.
    pub titles: Vec<String>,
    /// The other devices the deletions came from (as they name themselves).
    pub devices: Vec<String>,
}

/// When one sync would delete (move to Recently Deleted) more than 10 notes
/// that are in use here, and that is more than a quarter of them or more than
/// 100 notes, it asks first.
///
/// * More than 10: tidying up a few notes on another device never asks.
/// * A quarter: a forged index, a broken device or a notes folder that went
///   missing on one device all look like "everything is gone"; normal
///   deletions are rarely that large a share.
/// * 100: in a big collection even a smaller share is too much to restore
///   one by one, so it always asks.
fn too_many_deletions(deleting: usize, in_use: usize) -> bool {
    deleting > 10 && (deleting * 4 > in_use || deleting > 100)
}

/// A remembered failure to open the encryption settings (always the same for
/// the same `crypto.json` and passphrase).
#[derive(Debug, Clone)]
enum CipherFailure {
    Auth(String),
    Invalid(String),
}

impl CipherFailure {
    fn of(e: &Error) -> Option<Self> {
        match e {
            Error::Auth(m) => Some(CipherFailure::Auth(m.clone())),
            Error::Invalid(m) => Some(CipherFailure::Invalid(m.clone())),
            _ => None,
        }
    }

    fn error(&self) -> Error {
        match self {
            CipherFailure::Auth(m) => Error::Auth(m.clone()),
            CipherFailure::Invalid(m) => Error::Invalid(m.clone()),
        }
    }
}

pub struct SyncEngine {
    device_name: String,
    passphrase: Option<String>,
    remote: Remote,
    states: StateStore,
    cipher: tokio::sync::OnceCell<Option<Arc<Cipher>>>,
    /// `crypto.json` that failed to open (its hash) and why, so a wrong
    /// passphrase isn't run through the slow key derivation on every sync.
    cipher_failed: Mutex<Option<(String, CipherFailure)>>,
    running: tokio::sync::Mutex<()>,
    /// The deletions waiting for an answer: question token -> note ids.
    question: Mutex<Option<(String, BTreeSet<String>)>>,
    /// Answers given: note id -> delete (`true`) or keep (`false`). Used by the
    /// next sync, then forgotten.
    answers: Mutex<HashMap<String, bool>>,
}

impl std::fmt::Debug for SyncEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncEngine")
            .field("device_name", &self.device_name)
            .field("remote", &self.remote)
            .field("encrypted", &self.passphrase.is_some())
            .finish()
    }
}

/// Same hash as `NoteMeta::hash`: blake3 of the whole file, first 32 hex chars.
pub(crate) fn content_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex()[..32].to_string()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn depth(dir: &str) -> usize {
    if dir.is_empty() {
        0
    } else {
        dir.split('/').count()
    }
}

fn stem_of(path: &str) -> &str {
    let name = path.rsplit_once('/').map(|(_, f)| f).unwrap_or(path);
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

fn in_trash(path: &str) -> bool {
    dir_of(path) == TRASH_DIR
}

/// Write hint for `Library::write_raw`: only the folder matters.
fn hint(dir: &str) -> String {
    join(dir, "note.md")
}

fn same_version(h1: &str, p1: &str, h2: &str, p2: &str) -> bool {
    h1 == h2 && remote_dir(dir_of(p1)) == remote_dir(dir_of(p2))
}

/// The folder a note gets in the sync storage: its own, unless the storage
/// can't take that name (a control character, possible on Linux and macOS);
/// then the cleaned name, which is also what other devices make of it.
fn remote_dir(dir: &str) -> std::borrow::Cow<'_, str> {
    if dir.is_empty() || object_store::path::Path::parse(dir).is_ok() {
        dir.into()
    } else {
        library::clean_folder(dir).into()
    }
}

fn now_ms() -> i64 {
    note::now_ms()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    match tokio::runtime::Handle::try_current() {
        Ok(h) => h
            .spawn_blocking(f)
            .await
            .map_err(|e| Error::Other(format!("background task failed: {e}"))),
        Err(_) => Ok(f()),
    }
}

// ---------------------------------------------------------------------------
// Per-note planning
// ---------------------------------------------------------------------------

/// The local version of a note.
#[derive(Debug, Clone)]
struct Loc {
    path: String,
    hash: String,
    text: Option<String>,
    /// Not on disk: built from the base (a note deleted outside the app).
    synthetic: bool,
}

#[derive(Debug, Clone)]
struct BaseInfo {
    base: Base,
    text: Option<String>,
}

#[derive(Debug, Clone)]
enum Fetched {
    Text {
        text: String,
        /// When the storage says it was written (only used for timing).
        last_modified: i64,
        /// Encrypted objects written by 0.6+: the version they were uploaded
        /// as, authenticated by the encryption.
        sealed: Option<Sealed>,
    },
    Missing,
    /// Over the size limit: left alone.
    TooBig,
}

/// What an encrypted note object (0.6+) says about itself.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Sealed {
    vv: Vv,
    /// Logical path (folder + file name) it was uploaded with.
    path: String,
}

#[derive(Debug, Clone)]
struct Rem {
    entry: Entry,
    fetched: Option<Fetched>,
}

/// The remote version as we decided to treat it.
#[derive(Debug, Clone)]
struct LiveR {
    /// Effective entry: `hash` is the content actually stored.
    entry: Entry,
    text: Option<String>,
    /// Forced relation to the base (instead of comparing version vectors).
    rel: Option<VvOrd>,
    /// The manifest entry is wrong and must be rewritten.
    rewrite: bool,
    /// Whether the result may claim to include the remote entry's history.
    join_vv: bool,
    /// Hash of what is stored at `entry.path` (lets uploads skip identical PUTs).
    object_has: String,
}

#[derive(Debug, Clone)]
enum RView {
    None,
    Tomb(Entry),
    Live(Box<LiveR>),
}

#[derive(Debug, Clone)]
enum LocalOp {
    /// Create/replace a note from full text (folder from the hint).
    Write {
        hint: String,
        text: String,
    },
    /// A conflict copy: a new note with its own id.
    Copy {
        id: String,
        hint: String,
        text: String,
    },
    Purge,
}

#[derive(Debug, Clone)]
struct Upload {
    id: String,
    text: String,
    dir: String,
    vv: Vv,
    /// The current manifest entry (its path is reused when it still fits).
    prev: Option<Entry>,
    /// Hash of what is stored at `prev.path`.
    object_has: Option<String>,
    /// Keep the base flagged "deliberately absent locally".
    absent: bool,
}

#[derive(Debug, Clone)]
enum After {
    /// Remote unchanged by us: just remember this version as the base.
    SetBase {
        base: Base,
        text: Option<String>,
    },
    /// Rewrite the manifest entry without uploading the object.
    SetEntry {
        entry: Entry,
        text: Option<String>,
    },
    Upload(Upload),
    Tombstone {
        entry: Entry,
    },
    ForgetBase,
    /// Drop the manifest entry (its object was overwritten by another note).
    RemoveEntry,
}

#[derive(Debug, Clone, Default, PartialEq)]
enum Kind {
    #[default]
    Quiet,
    Download,
    Upload,
    Merge,
    Conflict(String),
    Purge,
}

#[derive(Debug, Default)]
struct Plan {
    id: String,
    /// Expected local hash before running `local` (`Some(None)` = absent).
    expect: Option<Option<String>>,
    local: Vec<LocalOp>,
    after: Vec<(String, After)>,
    kind: Kind,
    skip: bool,
    retry: bool,
    cancelled: bool,
    /// This plan deletes a note that is in use here (counted for the safety stop).
    deletes: Option<Deletion>,
}

#[derive(Debug, Clone)]
struct Deletion {
    title: String,
    /// The device it was deleted on (`None`: its file vanished here).
    device: Option<String>,
}

impl Plan {
    fn new(id: &str) -> Self {
        Plan {
            id: id.to_string(),
            ..Default::default()
        }
    }
}

struct Cx {
    me: String,
    device_name: String,
    now: i64,
    date: String,
    final_attempt: bool,
    /// Hashes of every local note (to recognise our own uploads).
    our_hashes: HashSet<String>,
    /// Versions uploaded by earlier syncs that may not have reached the manifest.
    pending: std::collections::BTreeMap<String, Pending>,
    /// End-to-end encrypted storage.
    encrypted: bool,
    /// Notes whose deletion the user refused ("Keep my notes"): their version
    /// here is sent again and wins over the deletion.
    keep: HashSet<String>,
}

fn base_of(e: &Entry) -> Base {
    Base {
        hash: e.hash.clone(),
        path: e.path.clone(),
        vv: e.vv.clone(),
        absent: false,
        kept: false,
    }
}

/// The title a note's text shows (for messages).
fn title_of_text(text: &str) -> String {
    let p = note::parse(text);
    let t = crate::lock::title_of(&p.fm, &p.body);
    if t.is_empty() { "Untitled".into() } else { t }
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map(|(_, f)| f).unwrap_or(path)
}

/// The note as it would look after "move to Recently Deleted".
fn trashed_text(text: &str, path: &str, now: i64) -> String {
    let p = note::parse(text);
    let mut fm = p.fm;
    if fm.deleted.is_none() {
        fm.deleted = Some(now / 1000 * 1000);
        fm.folder = Some(dir_of(path).to_string());
    }
    let body = rewrite_attachment_links(&p.body, depth(dir_of(path)), 1);
    note::serialize(&fm, &p.lead, &body)
}

/// A deterministic id for the conflict copy of (`id`, local version), so a
/// retried sync never creates two copies.
fn conflict_id(id: &str, local_hash: &str, updated: i64) -> String {
    let h = blake3::hash(format!("notter-conflict:{id}:{local_hash}").as_bytes());
    let mut r = [0u8; 16];
    r.copy_from_slice(&h.as_bytes()[..16]);
    ulid::Ulid::from_parts(updated.max(0) as u64, u128::from_le_bytes(r)).to_string()
}

fn resolve(cx: &Cx, id: &str, l: Option<&Loc>, b: Option<&BaseInfo>, r: Option<&Rem>) -> Plan {
    let mut plan = Plan::new(id);

    // 1. What is really on the remote side.
    let rv = match r {
        None => RView::None,
        Some(rem) if rem.entry.purged => RView::Tomb(rem.entry.clone()),
        Some(rem) => {
            let known = |h: &str| {
                l.filter(|l| l.hash == h)
                    .and_then(|l| l.text.clone())
                    .or_else(|| b.filter(|b| b.base.hash == h).and_then(|b| b.text.clone()))
            };
            let normal = |text: Option<String>| {
                RView::Live(Box::new(LiveR {
                    entry: rem.entry.clone(),
                    text,
                    rel: None,
                    rewrite: false,
                    join_vv: true,
                    object_has: rem.entry.hash.clone(),
                }))
            };
            match &rem.fetched {
                None => normal(known(&rem.entry.hash)),
                Some(Fetched::Missing) => {
                    // The manifest we read is probably stale (the object moved).
                    if !cx.final_attempt {
                        plan.retry = true;
                        return plan;
                    }
                    RView::None
                }
                Some(Fetched::TooBig) => {
                    plan.skip = true;
                    return plan;
                }
                Some(Fetched::Text {
                    text,
                    last_modified,
                    sealed,
                }) => {
                    let h = content_hash(text);
                    if h == rem.entry.hash {
                        normal(Some(text.clone()))
                    } else if let Some(p) = cx.pending.get(id).filter(|p| p.hash == h) {
                        // We uploaded this version in a sync that didn't finish: we know
                        // exactly what it is, so treat it as the remote version.
                        RView::Live(Box::new(LiveR {
                            entry: Entry {
                                hash: h.clone(),
                                vv: p.vv.clone(),
                                ..rem.entry.clone()
                            },
                            text: Some(text.clone()),
                            rel: None,
                            rewrite: true,
                            join_vv: true,
                            object_has: h,
                        }))
                    } else if cx.encrypted {
                        // The storage can't forge encrypted objects, but it can keep an
                        // old one and serve it again. So an object that isn't what the
                        // (encrypted, authentic) manifest says is only taken when the
                        // object itself says it is a newer version that the manifest
                        // hasn't caught up with (an upload whose manifest update was
                        // lost or is still on its way). Objects from before 0.6 say
                        // nothing, so they're never taken; the storage's own dates
                        // only decide how long to wait, never what to accept.
                        match sealed {
                            Some(s)
                                if matches!(
                                    vv_cmp(&s.vv, &rem.entry.vv),
                                    VvOrd::Greater | VvOrd::Concurrent
                                ) =>
                            {
                                if cx.now - last_modified < IN_FLUX_MS {
                                    // Probably another device is uploading right now.
                                    plan.skip = true;
                                    return plan;
                                }
                                RView::Live(Box::new(LiveR {
                                    entry: Entry {
                                        hash: h.clone(),
                                        vv: s.vv.clone(),
                                        path: s.path.clone(),
                                        deleted: note::parse(text).fm.deleted.is_some(),
                                        ..rem.entry.clone()
                                    },
                                    text: Some(text.clone()),
                                    rel: None,
                                    rewrite: true,
                                    join_vv: true,
                                    object_has: h,
                                }))
                            }
                            _ => {
                                // An old copy (or one we can't date): wait for the real one.
                                plan.skip = true;
                                return plan;
                            }
                        }
                    } else if note::parse(text).fm.id.as_deref() != Some(id) {
                        if cx.our_hashes.contains(&h) {
                            // One of our notes overwrote this one's file (a race): drop the
                            // entry; the devices that have the note will upload it again.
                            plan.after.push((id.to_string(), After::RemoveEntry));
                            RView::None
                        } else {
                            plan.skip = true;
                            return plan;
                        }
                    } else if let Some(bi) = b.filter(|b| b.base.hash == h) {
                        // The object holds our base version: the index entry is wrong.
                        RView::Live(Box::new(LiveR {
                            entry: Entry {
                                hash: h.clone(),
                                vv: bi.base.vv.clone(),
                                ..rem.entry.clone()
                            },
                            text: Some(text.clone()),
                            rel: Some(VvOrd::Equal),
                            rewrite: true,
                            join_vv: false,
                            object_has: h,
                        }))
                    } else if l.is_some_and(|l| l.hash == h) {
                        // The object holds our own unsynced version (an earlier attempt
                        // uploaded it): re-upload ours without claiming the entry's history.
                        if b.is_none() {
                            RView::None
                        } else {
                            RView::Live(Box::new(LiveR {
                                entry: rem.entry.clone(),
                                text: None,
                                rel: Some(VvOrd::Less),
                                rewrite: true,
                                join_vv: false,
                                object_has: h,
                            }))
                        }
                    } else if cx.now - last_modified < IN_FLUX_MS {
                        // Probably another device is uploading right now.
                        plan.skip = true;
                        return plan;
                    } else {
                        // Stale and unknown: take the content, but don't claim its history.
                        RView::Live(Box::new(LiveR {
                            entry: Entry {
                                hash: h.clone(),
                                vv: Vv::new(),
                                ..rem.entry.clone()
                            },
                            text: Some(text.clone()),
                            rel: if b.is_some() {
                                Some(VvOrd::Greater)
                            } else {
                                None
                            },
                            rewrite: true,
                            join_vv: false,
                            object_has: h,
                        }))
                    }
                }
            }
        }
    };

    let me = cx.me.as_str();
    // A text that should have been loaded but wasn't (say, a damaged base file
    // or a race with another program) leaves the note for the next sync: a
    // skipped plan changes nothing, and a crash would stop sync altogether.
    let upload = |plan: &mut Plan, l: &Loc, vv: Vv, prev: Option<&LiveR>, absent: bool| {
        let Some(text) = l.text.clone() else {
            plan.skip = true;
            return;
        };
        if l.synthetic && !absent {
            plan.expect = Some(None);
            plan.local.push(LocalOp::Write {
                hint: l.path.clone(),
                text: text.clone(),
            });
        }
        plan.after.push((
            plan.id.clone(),
            After::Upload(Upload {
                id: plan.id.clone(),
                dir: dir_of(&l.path).to_string(),
                text,
                vv,
                prev: prev.map(|p| p.entry.clone()),
                object_has: prev.map(|p| p.object_has.clone()),
                absent,
            }),
        ));
        plan.kind = Kind::Upload;
    };
    let remote_after = |r: &LiveR, vv: Option<Vv>, text: Option<String>| -> After {
        match vv {
            Some(vv) => After::SetEntry {
                entry: Entry {
                    vv,
                    ..r.entry.clone()
                },
                text,
            },
            None if r.rewrite => After::SetEntry {
                entry: r.entry.clone(),
                text,
            },
            None => After::SetBase {
                base: base_of(&r.entry),
                text,
            },
        }
    };
    let download = |plan: &mut Plan, l: Option<&Loc>, r: &LiveR, vv: Option<Vv>| {
        let Some(text) = r.text.clone() else {
            plan.skip = true;
            return;
        };
        plan.expect = Some(l.filter(|l| !l.synthetic).map(|l| l.hash.clone()));
        plan.local.push(LocalOp::Write {
            hint: r.entry.path.clone(),
            text: text.clone(),
        });
        let after = remote_after(r, vv, Some(text));
        plan.after.push((plan.id.clone(), after));
        plan.kind = Kind::Download;
    };
    // Both sides changed: merge (with the base if there is a common one).
    let merge = |plan: &mut Plan,
                 base: Option<&BaseInfo>,
                 l: &Loc,
                 r: &LiveR,
                 vv: Vv,
                 always_write: bool| {
        let (Some(ltext), Some(rtext)) = (l.text.clone(), r.text.clone()) else {
            plan.skip = true;
            return;
        };
        let btext = base.and_then(|b| b.text.clone());
        let base_side = base.zip(btext.as_deref()).map(|(b, t)| Side {
            text: t,
            path: &b.base.path,
        });
        let res = merge::merge_notes(
            base_side,
            Side {
                text: &ltext,
                path: &l.path,
            },
            Side {
                text: &rtext,
                path: &r.entry.path,
            },
        );
        plan.expect = Some(if l.synthetic {
            None
        } else {
            Some(l.hash.clone())
        });
        match res {
            Merged::Clean { text, dir } => {
                let h = content_hash(&text);
                if same_version(&h, &join(&dir, "x"), &r.entry.hash, &r.entry.path) {
                    if l.synthetic || l.hash != r.entry.hash {
                        plan.local.push(LocalOp::Write {
                            hint: r.entry.path.clone(),
                            text: rtext.clone(),
                        });
                    }
                    let after = remote_after(r, always_write.then_some(vv), Some(rtext));
                    plan.after.push((plan.id.clone(), after));
                    plan.kind = if l.hash == r.entry.hash {
                        Kind::Quiet
                    } else {
                        Kind::Merge
                    };
                } else {
                    if l.synthetic || !same_version(&h, &join(&dir, "x"), &l.hash, &l.path) {
                        plan.local.push(LocalOp::Write {
                            hint: hint(&dir),
                            text: text.clone(),
                        });
                    }
                    plan.after.push((
                        plan.id.clone(),
                        After::Upload(Upload {
                            id: plan.id.clone(),
                            text,
                            dir,
                            vv,
                            prev: Some(r.entry.clone()),
                            object_has: Some(r.object_has.clone()),
                            absent: false,
                        }),
                    ));
                    plan.kind = Kind::Merge;
                }
            }
            Merged::Conflict => {
                // Keep both: the note takes the remote version, ours becomes a copy.
                let lp = note::parse(&ltext);
                let copy_id = conflict_id(&plan.id, &l.hash, lp.fm.updated.unwrap_or(0));
                let mut copy = merge::conflict_copy(&ltext, &copy_id, &cx.device_name, &cx.date);
                // A plain copy of a note the other side locked stays here until it's locked.
                let held = crate::lock::hold_copy(&mut copy, &rtext);
                let copy_dir = dir_of(&l.path).to_string();
                plan.local.push(LocalOp::Copy {
                    id: copy_id.clone(),
                    hint: hint(&copy_dir),
                    text: copy.clone(),
                });
                plan.local.push(LocalOp::Write {
                    hint: r.entry.path.clone(),
                    text: rtext.clone(),
                });
                if !held {
                    plan.after.push((
                        copy_id.clone(),
                        After::Upload(Upload {
                            id: copy_id,
                            text: copy,
                            dir: copy_dir,
                            vv: vv_bump(&Vv::new(), me),
                            prev: None,
                            object_has: None,
                            absent: false,
                        }),
                    ));
                }
                let after = remote_after(r, always_write.then_some(vv), Some(rtext));
                plan.after.push((plan.id.clone(), after));
                let title = crate::lock::title_of(&lp.fm, &lp.body);
                plan.kind = Kind::Conflict(if title.is_empty() {
                    "Untitled".into()
                } else {
                    title
                });
            }
        }
    };

    // 2. Decide.
    let Some(bi) = b else {
        // Never synced this id.
        match (l, &rv) {
            (None, RView::None | RView::Tomb(_)) => {}
            (None, RView::Live(r)) => download(
                &mut plan,
                None,
                r,
                r.rewrite.then(|| vv_bump(&r.entry.vv, me)),
            ),
            (Some(l), RView::None) => upload(&mut plan, l, vv_bump(&Vv::new(), me), None, false),
            (Some(l), RView::Tomb(t)) => upload(&mut plan, l, vv_bump(&t.vv, me), None, false),
            (Some(l), RView::Live(r)) => {
                if same_version(&l.hash, &l.path, &r.entry.hash, &r.entry.path) {
                    let after = remote_after(
                        r,
                        r.rewrite.then(|| vv_bump(&r.entry.vv, me)),
                        l.text.clone(),
                    );
                    plan.after.push((id.to_string(), after));
                } else {
                    let history = if r.join_vv {
                        r.entry.vv.clone()
                    } else {
                        Vv::new()
                    };
                    merge(&mut plan, None, l, r, vv_bump(&history, me), true);
                }
            }
        }
        return plan;
    };

    let base = &bi.base;
    let r_rel = |r: &LiveR| r.rel.unwrap_or_else(|| vv_cmp(&r.entry.vv, &base.vv));
    let r_vv = |r: &LiveR| {
        if r.join_vv {
            r.entry.vv.clone()
        } else {
            Vv::new()
        }
    };

    // Gone locally.
    let l = match l {
        Some(l) => l,
        None => {
            let changed_remotely = |r: &LiveR| {
                !same_version(&r.entry.hash, &r.entry.path, &base.hash, &base.path)
                    && r_rel(r) != VvOrd::Less
            };
            if base.absent {
                // We deleted it outside the app earlier and told the others.
                match &rv {
                    RView::None | RView::Tomb(_) => {
                        plan.after.push((id.to_string(), After::ForgetBase))
                    }
                    RView::Live(r) if changed_remotely(r) => download(&mut plan, None, r, None),
                    RView::Live(r)
                        if r_rel(r) == VvOrd::Less
                            && !same_version(
                                &r.entry.hash,
                                &r.entry.path,
                                &base.hash,
                                &base.path,
                            ) =>
                    {
                        // Our trash upload got lost: send it again.
                        if let Some(text) = bi.text.clone() {
                            let l = Loc {
                                path: base.path.clone(),
                                hash: base.hash.clone(),
                                text: Some(text),
                                synthetic: true,
                            };
                            upload(&mut plan, &l, base.vv.clone(), Some(r), true);
                        }
                    }
                    RView::Live(_) => {}
                }
                return plan;
            }
            if in_trash(&base.path) {
                // Permanently deleted here.
                match &rv {
                    RView::None | RView::Tomb(_) => {
                        plan.after.push((id.to_string(), After::ForgetBase))
                    }
                    RView::Live(r) if changed_remotely(r) => download(&mut plan, None, r, None),
                    RView::Live(r) => {
                        let entry = Entry {
                            path: r.entry.path.clone(),
                            hash: base.hash.clone(),
                            updated: cx.now,
                            device: cx.device_name.clone(),
                            deleted: true,
                            purged: true,
                            vv: vv_bump(&vv_join(&base.vv, &r_vv(r)), me),
                        };
                        plan.after
                            .push((id.to_string(), After::Tombstone { entry }));
                        plan.kind = Kind::Purge;
                    }
                }
                return plan;
            }
            // A live note vanished (deleted outside the app): it becomes a move to
            // Recently Deleted for the other devices; we don't bring it back here.
            let Some(text) = bi.text.as_deref() else {
                plan.skip = true;
                return plan;
            };
            match &rv {
                RView::None | RView::Tomb(_) => {
                    plan.after.push((id.to_string(), After::ForgetBase))
                }
                RView::Live(r) if changed_remotely(r) => download(&mut plan, None, r, None),
                RView::Live(_) if cx.keep.contains(id) => {
                    // "Keep my notes": put the file back as it was at the last sync.
                    plan.expect = Some(None);
                    plan.local.push(LocalOp::Write {
                        hint: base.path.clone(),
                        text: text.to_string(),
                    });
                }
                RView::Live(r) => {
                    plan.deletes = Some(Deletion {
                        title: title_of_text(text),
                        device: None,
                    });
                    let t = trashed_text(text, &base.path, cx.now);
                    let l = Loc {
                        path: join(TRASH_DIR, "note.md"),
                        hash: content_hash(&t),
                        text: Some(t),
                        synthetic: true,
                    };
                    upload(
                        &mut plan,
                        &l,
                        vv_bump(&vv_join(&base.vv, &r_vv(r)), me),
                        Some(r),
                        true,
                    );
                }
            }
            return plan;
        }
    };

    let l_same = same_version(&l.hash, &l.path, &base.hash, &base.path);
    match &rv {
        // Deleted for good elsewhere and kept in Recently Deleted here (its
        // tombstone may have expired since): nothing to do until it's touched.
        RView::None | RView::Tomb(_) if base.kept && l_same => {}
        RView::None => {
            // Our entry is missing (a lost manifest update, or the storage was reset).
            let vv = if l_same {
                base.vv.clone()
            } else {
                vv_bump(&base.vv, me)
            };
            upload(&mut plan, l, vv, None, false);
        }
        RView::Tomb(t) => {
            if vv_cmp(&t.vv, &base.vv) == VvOrd::Greater && l_same && in_trash(&l.path) {
                // Emptied from Recently Deleted elsewhere: erase it here too.
                plan.expect = Some(Some(l.hash.clone()));
                plan.local.push(LocalOp::Purge);
                plan.after.push((id.to_string(), After::ForgetBase));
                plan.kind = Kind::Purge;
            } else if vv_cmp(&t.vv, &base.vv) == VvOrd::Greater && l_same && !cx.keep.contains(id) {
                // Deleted for good elsewhere while still in use here: move it to
                // Recently Deleted here instead of erasing it, so there's always
                // a way back. It isn't sent back to the others (`kept`).
                let Some(text) = l.text.as_deref() else {
                    plan.skip = true;
                    return plan;
                };
                let trashed = trashed_text(text, &l.path, cx.now);
                let path = join(TRASH_DIR, file_name(&l.path));
                plan.expect = Some(Some(l.hash.clone()));
                plan.local.push(LocalOp::Write {
                    hint: path.clone(),
                    text: trashed.clone(),
                });
                plan.after.push((
                    id.to_string(),
                    After::SetBase {
                        base: Base {
                            hash: content_hash(&trashed),
                            path,
                            vv: t.vv.clone(),
                            absent: false,
                            kept: true,
                        },
                        text: Some(trashed),
                    },
                ));
                plan.kind = Kind::Purge;
                plan.deletes = Some(Deletion {
                    title: title_of_text(text),
                    device: Some(t.device.clone()),
                });
            } else {
                // Edited here (or never seen the deletion): the edit wins.
                upload(
                    &mut plan,
                    l,
                    vv_bump(&vv_join(&t.vv, &base.vv), me),
                    None,
                    false,
                );
            }
        }
        RView::Live(r) => {
            let r_same = same_version(&r.entry.hash, &r.entry.path, &base.hash, &base.path);
            let rel = r_rel(r);
            if r_same {
                if !l_same {
                    upload(
                        &mut plan,
                        l,
                        vv_bump(&vv_join(&base.vv, &r_vv(r)), me),
                        Some(r),
                        false,
                    );
                } else if r.rewrite || rel == VvOrd::Less {
                    let entry = Entry {
                        vv: vv_join(&base.vv, &r_vv(r)),
                        ..r.entry.clone()
                    };
                    plan.after
                        .push((id.to_string(), After::SetEntry { entry, text: None }));
                } else if r.entry.path != base.path || r.entry.vv != base.vv {
                    plan.after.push((
                        id.to_string(),
                        After::SetBase {
                            base: base_of(&r.entry),
                            text: None,
                        },
                    ));
                }
                return plan;
            }
            match rel {
                VvOrd::Less => {
                    // The remote is older than our base: our last upload was lost.
                    let vv = if l_same {
                        base.vv.clone()
                    } else {
                        vv_bump(&base.vv, me)
                    };
                    upload(&mut plan, l, vv, Some(r), false);
                }
                VvOrd::Greater => {
                    let vv = vv_bump(if r.join_vv { &r.entry.vv } else { &base.vv }, me);
                    // Moved to Recently Deleted elsewhere while in use here.
                    let trashes = !in_trash(&l.path)
                        && r.text
                            .as_deref()
                            .is_some_and(|t| note::parse(t).fm.deleted.is_some());
                    if same_version(&l.hash, &l.path, &r.entry.hash, &r.entry.path) {
                        let after = remote_after(r, r.rewrite.then_some(vv), l.text.clone());
                        plan.after.push((id.to_string(), after));
                    } else if l_same && trashes && cx.keep.contains(id) {
                        // "Keep my notes": our version wins over the deletion.
                        upload(
                            &mut plan,
                            l,
                            vv_bump(&vv_join(&base.vv, &r_vv(r)), me),
                            Some(r),
                            false,
                        );
                    } else if l_same {
                        if trashes {
                            plan.deletes = Some(Deletion {
                                title: title_of_text(l.text.as_deref().unwrap_or_default()),
                                device: Some(r.entry.device.clone()),
                            });
                        }
                        download(&mut plan, Some(l), r, r.rewrite.then_some(vv));
                    } else {
                        merge(&mut plan, Some(bi), l, r, vv, r.rewrite);
                    }
                }
                VvOrd::Equal | VvOrd::Concurrent => {
                    // Written without seeing our version: no common base to merge from.
                    let vv = vv_bump(&vv_join(&base.vv, &r_vv(r)), me);
                    if same_version(&l.hash, &l.path, &r.entry.hash, &r.entry.path) {
                        let after = remote_after(r, Some(vv), l.text.clone());
                        plan.after.push((id.to_string(), after));
                    } else {
                        merge(&mut plan, None, l, r, vv, true);
                    }
                }
            }
        }
    }
    plan
}

// ---------------------------------------------------------------------------
// Remote path allocation
// ---------------------------------------------------------------------------

/// Keeps remote paths unique (case-insensitively) across notes.
#[derive(Debug, Default)]
struct PathAlloc {
    used: HashMap<String, String>,
}

const BLOCKED: &str = "\u{0}blocked";

impl PathAlloc {
    fn from_manifest(m: Option<&Manifest>) -> Self {
        let mut a = PathAlloc::default();
        if let Some(m) = m {
            for (id, e) in &m.notes {
                if !e.purged {
                    a.used.insert(e.path.to_lowercase(), id.clone());
                }
            }
        }
        a
    }

    fn free_for(&self, path: &str, id: &str) -> bool {
        self.used
            .get(&path.to_lowercase())
            .is_none_or(|owner| owner == id)
    }

    /// Picks (and claims) the first free path for the note: its current path if
    /// that still matches the title, else "Title.md", "Title 2.md", …
    fn claim(&mut self, id: &str, dir: &str, title: &str, prev: Option<&str>) -> String {
        let stem = safe_name(if title.is_empty() { "New Note" } else { title });
        let mut cands: Vec<String> = Vec::new();
        if let Some(p) = prev
            && dir_of(p) == dir
            && (stem_of(p) == stem || strip_dedup_suffix(stem_of(p)) == stem)
        {
            cands.push(p.to_string());
        }
        cands.push(join(dir, &format!("{stem}.md")));
        cands.extend((2..100).map(|n| join(dir, &format!("{stem} {n}.md"))));
        cands.push(join(dir, &format!("{stem} {id}.md")));
        let chosen = cands
            .into_iter()
            .find(|c| self.free_for(c, id))
            .unwrap_or_else(|| join(dir, &format!("{id}.md")));
        self.used.retain(|_, owner| owner != id);
        self.used.insert(chosen.to_lowercase(), id.to_string());
        chosen
    }

    fn block(&mut self, path: &str) {
        self.used.insert(path.to_lowercase(), BLOCKED.to_string());
    }
}

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// Associated data of note objects written before 0.6 (just the note text).
fn note_aad(id: &str) -> Vec<u8> {
    format!("notter:note:{id}").into_bytes()
}

/// Associated data of note objects written by 0.6+, whose plain text is
/// `{"vv":…,"path":…}\n<note text>`. Different from the old one, so an older
/// app can't mistake the header for part of the note.
fn note_aad_v2(id: &str) -> Vec<u8> {
    format!("notter:note2:{id}").into_bytes()
}

/// Encrypts a note together with the version it is uploaded as.
fn seal_note(c: &Cipher, id: &str, text: &str, vv: &Vv, path: &str) -> Result<Vec<u8>> {
    let header = serde_json::to_vec(&Sealed {
        vv: vv.clone(),
        path: path.to_string(),
    })
    .map_err(|e| Error::Other(e.to_string()))?;
    let mut plain = Vec::with_capacity(header.len() + 1 + text.len());
    plain.extend_from_slice(&header);
    plain.push(b'\n');
    plain.extend_from_slice(text.as_bytes());
    c.encrypt(&plain, &note_aad_v2(id))
}

/// Decrypts a note object of either kind; `None` if it isn't an intact
/// object of this note.
fn open_note(c: &Cipher, id: &str, bytes: &[u8]) -> Option<(String, Option<Sealed>)> {
    if let Ok(plain) = c.decrypt(bytes, &note_aad_v2(id)) {
        let nl = plain.iter().position(|&b| b == b'\n')?;
        let sealed: Sealed = serde_json::from_slice(&plain[..nl]).ok()?;
        let text = String::from_utf8(plain[nl + 1..].to_vec()).ok()?;
        return Some((text, Some(sealed)));
    }
    let plain = c.decrypt(bytes, &note_aad(id)).ok()?;
    Some((String::from_utf8(plain).ok()?, None))
}

fn att_aad(name: &str) -> Vec<u8> {
    format!("notter:att:{name}").into_bytes()
}

const MANIFEST_AAD: &[u8] = b"notter:manifest";

/// An attachment name and its bytes.
type Download = (String, Vec<u8>);

/// The notes folder moved, unchanged, from `from` to `to` (Android: from
/// inside Notter to a visible folder, or back). The sync state in `state_dir`
/// is about the notes folder it was made with (its bases are cleared when the
/// folder changes, as for a different folder of notes); this says it's the
/// same notes in a new place, so the next sync carries on where the last one
/// left off. Call it while no sync runs. False if the state wasn't about
/// `from` (then nothing changes).
pub fn notes_folder_moved(
    state_dir: &std::path::Path,
    from: &std::path::Path,
    to: &std::path::Path,
) -> Result<bool> {
    let states = StateStore::new(state_dir.to_path_buf());
    let mut st = states.load()?;
    if st.root.as_deref() != Some(from.to_string_lossy().as_ref()) {
        return Ok(false);
    }
    st.root = Some(to.to_string_lossy().into_owned());
    states.save(&st)?;
    Ok(true)
}

impl SyncEngine {
    /// Creates the engine. Cheap: nothing is contacted until [`SyncEngine::sync`]
    /// or [`SyncEngine::test_connection`].
    pub fn new(config: SyncConfig, state_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&state_dir)?;
        let remote = Remote::new(&config.backend)?;
        Ok(SyncEngine {
            device_name: config.device_name.trim().to_string(),
            passphrase: config.passphrase.filter(|p| !p.is_empty()),
            remote,
            states: StateStore::new(state_dir),
            cipher: tokio::sync::OnceCell::new(),
            cipher_failed: Mutex::new(None),
            running: tokio::sync::Mutex::new(()),
            question: Mutex::new(None),
            answers: Mutex::new(HashMap::new()),
        })
    }

    /// The user's answer to [`SyncReport::question`]: `delete` = "Delete them"
    /// (they go to Recently Deleted), otherwise "Keep my notes" (nothing is
    /// deleted, and this device's versions are sent again so the other devices
    /// get them back). Used by the next sync. `false` if `token` isn't the
    /// current question any more (sync again to get the new one).
    pub fn answer_deletions(&self, token: &str, delete: bool) -> bool {
        let mut q = lock(&self.question);
        match q.take() {
            Some((t, ids)) if t == token => {
                let mut answers = lock(&self.answers);
                for id in ids {
                    answers.insert(id, delete);
                }
                true
            }
            other => {
                *q = other;
                false
            }
        }
    }

    /// Whether `passphrase` may be used: new encrypted storage needs at least
    /// [`MIN_NEW_PASSPHRASE_CHARS`] characters; storage that already has
    /// encryption settings accepts whatever passphrase it was set up with.
    /// Only contacts the storage for a short passphrase.
    pub async fn check_new_passphrase(&self) -> Result<()> {
        match &self.passphrase {
            Some(p) if p.chars().count() < MIN_NEW_PASSPHRASE_CHARS => {
                if self.remote.head(CRYPTO_KEY).await?.is_some() {
                    Ok(())
                } else {
                    Err(Error::Invalid(SHORT_PASSPHRASE.into()))
                }
            }
            _ => Ok(()),
        }
    }

    fn short_passphrase(&self) -> bool {
        self.passphrase
            .as_ref()
            .is_some_and(|p| p.chars().count() < MIN_NEW_PASSPHRASE_CHARS)
    }

    /// Opens `crypto.json` with the passphrase (slow on purpose), remembering a
    /// failure for these exact bytes so it isn't repeated on every sync.
    async fn open_header(&self, bytes: &[u8]) -> Result<Cipher> {
        let key = blake3::hash(bytes).to_hex().to_string();
        if let Some((k, f)) = lock(&self.cipher_failed).as_ref()
            && *k == key
        {
            return Err(f.error());
        }
        let header = parse_header(bytes)?;
        let pass = self.passphrase.clone().unwrap_or_default();
        let r = blocking(move || Cipher::open(&pass, &header)).await?;
        if let Err(e) = &r
            && let Some(f) = CipherFailure::of(e)
        {
            *lock(&self.cipher_failed) = Some((key, f));
        }
        r
    }

    fn encrypted(&self) -> bool {
        self.passphrase.is_some()
    }

    fn manifest_key(&self) -> &'static str {
        if self.encrypted() {
            MANIFEST_ENC_KEY
        } else {
            MANIFEST_KEY
        }
    }

    fn note_key(&self, id: &str, path: &str) -> String {
        if self.encrypted() {
            format!(".notter/e/{id}")
        } else {
            path.to_string()
        }
    }

    fn att_key(&self, name: &str) -> String {
        if self.encrypted() {
            format!(".notter/a/{}", content_hash(name))
        } else {
            join(ATTACHMENTS_DIR, name)
        }
    }

    /// Checks that the storage can be listed, written, read and deleted, and that
    /// the encryption setting / passphrase matches it.
    pub async fn test_connection(&self) -> Result<()> {
        self.remote.list_dir(".notter").await?;
        let probe = format!(
            ".notter/probe-{}",
            ulid::Ulid::generate().to_string().to_lowercase()
        );
        let data = format!("Notter connection test from {}", self.device_name).into_bytes();
        let _ = self
            .remote
            .put(&probe, data.clone(), PutMode::Overwrite)
            .await?;
        let back = self.remote.get(&probe, MAX_SMALL_BYTES).await;
        let _ = self.remote.delete(&probe).await;
        let back = back?;
        match back {
            Some(g) if g.bytes == data => {}
            Some(_) => {
                return Err(Error::Remote(
                    "The sync storage returned different data than was written.".into(),
                ));
            }
            None => {
                return Err(Error::Remote(
                    "A test file written to the sync storage could not be read back.".into(),
                ));
            }
        }
        let header = self.remote.get(CRYPTO_KEY, MAX_SMALL_BYTES).await?;
        match (&self.passphrase, header) {
            (None, None) => Ok(()),
            (None, Some(_)) => Err(Error::Auth(NEEDS_PASSPHRASE.into())),
            (Some(_), Some(g)) => {
                self.open_header(&g.bytes).await?;
                Ok(())
            }
            (Some(_), None) => {
                if self.remote.head(MANIFEST_KEY).await?.is_some() {
                    Err(Error::Invalid(PLAIN_BUCKET.into()))
                } else if self.short_passphrase() {
                    Err(Error::Invalid(SHORT_PASSPHRASE.into()))
                } else {
                    Ok(())
                }
            }
        }
    }

    async fn cipher(&self) -> Result<Option<Arc<Cipher>>> {
        let c = self.cipher.get_or_try_init(|| self.init_cipher()).await?;
        Ok(c.clone())
    }

    async fn init_cipher(&self) -> Result<Option<Arc<Cipher>>> {
        let header = self.remote.get(CRYPTO_KEY, MAX_SMALL_BYTES).await?;
        let Some(pass) = self.passphrase.clone() else {
            return match header {
                None => Ok(None),
                Some(_) => Err(Error::Auth(NEEDS_PASSPHRASE.into())),
            };
        };
        if let Some(g) = header {
            let c = self.open_header(&g.bytes).await?;
            return Ok(Some(Arc::new(c)));
        }
        if self.remote.head(MANIFEST_KEY).await?.is_some() {
            return Err(Error::Invalid(PLAIN_BUCKET.into()));
        }
        // Setting up new encrypted storage: only with a long enough passphrase.
        if self.short_passphrase() {
            return Err(Error::Invalid(SHORT_PASSPHRASE.into()));
        }
        let (header, c) = blocking(move || Cipher::create(&pass)).await??;
        let json = serde_json::to_vec_pretty(&header).map_err(|e| Error::Other(e.to_string()))?;
        match self.remote.put(CRYPTO_KEY, json, PutMode::Create).await? {
            Ok(_) => Ok(Some(Arc::new(c))),
            Err(_) => {
                // Another device set it up at the same moment: use theirs.
                let g = self
                    .remote
                    .get(CRYPTO_KEY, MAX_SMALL_BYTES)
                    .await?
                    .ok_or_else(|| {
                        Error::Remote("encryption settings vanished from the sync storage".into())
                    })?;
                let c = self.open_header(&g.bytes).await?;
                Ok(Some(Arc::new(c)))
            }
        }
    }

    /// Syncs the library with the remote storage. Safe to call at any time; a
    /// second call while one is running waits for it. The library lock is only
    /// held for short local steps, never during network I/O.
    ///
    /// Never panics: an unexpected internal failure comes back as an error, so
    /// a background sync loop keeps running.
    pub async fn sync(&self, lib: &Mutex<Library>) -> Result<SyncReport> {
        use futures_util::FutureExt;
        match std::panic::AssertUnwindSafe(self.sync_inner(lib))
            .catch_unwind()
            .await
        {
            Ok(r) => r,
            Err(panic) => {
                let what = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                Err(Error::Other(format!(
                    "Sync stopped because of an unexpected problem ({what}). It will try again; if this keeps happening, please report it."
                )))
            }
        }
    }

    async fn sync_inner(&self, lib: &Mutex<Library>) -> Result<SyncReport> {
        let _running = self.running.lock().await;
        let mut report = SyncReport::default();
        // Answers given before this sync started (later ones wait for the next).
        let answers: HashMap<String, bool> = lock(&self.answers).clone();
        for attempt in 1..=MAX_ATTEMPTS {
            if self
                .sync_once(lib, &mut report, attempt == MAX_ATTEMPTS, &answers)
                .await?
            {
                for v in [
                    &mut report.changes.changed,
                    &mut report.changes.removed,
                    &mut report.left_out,
                ] {
                    v.sort();
                    v.dedup();
                }
                // Applied (or moot now): forget them.
                let mut a = lock(&self.answers);
                for (id, delete) in &answers {
                    if a.get(id) == Some(delete) {
                        a.remove(id);
                    }
                }
                return Ok(report);
            }
            tokio::time::sleep(std::time::Duration::from_millis(150 * attempt as u64)).await;
        }
        Err(Error::Remote(
            "Another device kept changing the sync storage at the same time. Sync will try again shortly.".into(),
        ))
    }

    async fn fetch_manifest(
        &self,
        cipher: Option<&Cipher>,
        cache: Option<ManifestCache>,
    ) -> Result<(
        Option<Manifest>,
        Option<UpdateVersion>,
        Option<ManifestCache>,
    )> {
        let etag = cache.as_ref().and_then(|c| c.e_tag.clone());
        let decode = |bytes: &[u8]| -> Result<Manifest> {
            let plain;
            let bytes = match cipher {
                Some(c) => {
                    plain = c.decrypt(bytes, MANIFEST_AAD)?;
                    &plain[..]
                }
                None => bytes,
            };
            let m: Manifest = serde_json::from_slice(bytes)
                .map_err(|e| Error::Remote(format!("the sync manifest is damaged: {e}")))?;
            if m.version > MANIFEST_VERSION {
                return Err(Error::Invalid(
                    "The sync storage was written by a newer version of Notter. Update the app to keep syncing.".into(),
                ));
            }
            Ok(m)
        };
        match self
            .remote
            .fetch(self.manifest_key(), etag.as_deref(), MAX_MANIFEST_BYTES)
            .await?
        {
            Fetch::TooBig => Err(remote::too_big(self.manifest_key(), MAX_MANIFEST_BYTES)),
            Fetch::NotModified => {
                let c = cache.ok_or_else(|| {
                    Error::Remote("the sync storage answered \"not modified\" unasked".into())
                })?;
                let v = UpdateVersion {
                    e_tag: c.e_tag.clone(),
                    version: c.version.clone(),
                };
                Ok((Some(c.manifest), Some(v), None))
            }
            Fetch::Missing => Ok((None, None, None)),
            Fetch::Got(g) => {
                let m = decode(&g.bytes)?;
                let v = UpdateVersion {
                    e_tag: g.e_tag.clone(),
                    version: g.version.clone(),
                };
                let fresh = ManifestCache {
                    e_tag: g.e_tag,
                    version: g.version,
                    manifest: m.clone(),
                };
                Ok((Some(m), Some(v), Some(fresh)))
            }
        }
    }

    async fn fetch_note(
        &self,
        id: &str,
        entry: &Entry,
        cipher: Option<&Cipher>,
    ) -> Result<Fetched> {
        let key = self.note_key(id, &entry.path);
        let g = match self.remote.fetch(&key, None, MAX_NOTE_OBJECT_BYTES).await? {
            Fetch::Got(g) => g,
            Fetch::TooBig => return Ok(Fetched::TooBig),
            Fetch::Missing | Fetch::NotModified => return Ok(Fetched::Missing),
        };
        let last_modified = g.last_modified.timestamp_millis();
        let (text, sealed) = match cipher {
            Some(c) => match open_note(c, id, &g.bytes) {
                Some(t) => t,
                None => return Ok(Fetched::Missing),
            },
            None => match String::from_utf8(g.bytes) {
                Ok(t) => (t, None),
                Err(_) => return Ok(Fetched::Missing),
            },
        };
        Ok(Fetched::Text {
            text,
            last_modified,
            sealed,
        })
    }

    /// Is the object at `key` (plain mode) a version of note `id`?
    async fn object_is(&self, key: &str, id: &str) -> Result<bool> {
        Ok(
            match self.remote.fetch(key, None, MAX_NOTE_OBJECT_BYTES).await? {
                Fetch::Got(g) => String::from_utf8(g.bytes)
                    .ok()
                    .is_some_and(|t| note::parse(&t).fm.id.as_deref() == Some(id)),
                // Something too big to be a note: certainly not this one.
                Fetch::TooBig => false,
                Fetch::Missing | Fetch::NotModified => true,
            },
        )
    }

    /// Uploads one note; returns its new manifest entry and whether an object was written.
    async fn upload_note(
        &self,
        u: &Upload,
        alloc: &Mutex<PathAlloc>,
        cipher: Option<&Cipher>,
    ) -> Result<(Entry, bool)> {
        let p = note::parse(&u.text);
        let title = crate::lock::title_of(&p.fm, &p.body);
        let hash = content_hash(&u.text);
        let prev_path = u
            .prev
            .as_ref()
            .filter(|e| !e.purged)
            .map(|e| e.path.clone());
        let entry = |path: String| Entry {
            path,
            hash: hash.clone(),
            updated: p.fm.updated.unwrap_or(0),
            device: self.device_name.clone(),
            deleted: p.fm.deleted.is_some(),
            purged: false,
            vv: u.vv.clone(),
        };
        let unchanged_object = u.object_has.as_deref() == Some(hash.as_str());
        if let Some(c) = cipher {
            let path = lock(alloc).claim(&u.id, &remote_dir(&u.dir), &title, prev_path.as_deref());
            if unchanged_object {
                return Ok((entry(path), false));
            }
            let bytes = seal_note(c, &u.id, &u.text, &u.vv, &path)?;
            let _ = self
                .remote
                .put(&self.note_key(&u.id, &path), bytes, PutMode::Overwrite)
                .await?;
            return Ok((entry(path), true));
        }
        let bytes = u.text.as_bytes().to_vec();
        for _ in 0..120 {
            let cand = lock(alloc).claim(&u.id, &remote_dir(&u.dir), &title, prev_path.as_deref());
            if prev_path.as_deref() == Some(cand.as_str()) {
                if unchanged_object {
                    return Ok((entry(cand), false));
                }
                let _ = self.remote.put(&cand, bytes, PutMode::Overwrite).await?;
                return Ok((entry(cand), true));
            }
            // A path new to this note: never overwrite another note's file.
            if self.remote.cas() {
                match self
                    .remote
                    .put(&cand, bytes.clone(), PutMode::Create)
                    .await?
                {
                    Ok(_) => return Ok((entry(cand), true)),
                    Err(_) if self.object_is(&cand, &u.id).await? => {
                        let _ = self.remote.put(&cand, bytes, PutMode::Overwrite).await?;
                        return Ok((entry(cand), true));
                    }
                    Err(_) => lock(alloc).block(&cand),
                }
            } else if self.remote.head(&cand).await?.is_none()
                || self.object_is(&cand, &u.id).await?
            {
                let _ = self.remote.put(&cand, bytes, PutMode::Overwrite).await?;
                return Ok((entry(cand), true));
            } else {
                lock(alloc).block(&cand);
            }
        }
        Err(Error::Remote(format!(
            "couldn't find a free file name for \"{title}\" in the sync storage"
        )))
    }

    /// One sync cycle. `Ok(false)` = the remote changed underneath us, run again.
    async fn sync_once(
        &self,
        lib: &Mutex<Library>,
        report: &mut SyncReport,
        final_attempt: bool,
        answers: &HashMap<String, bool>,
    ) -> Result<bool> {
        let cipher = self.cipher().await?;
        let cipher = cipher.as_deref();
        let mut st = self.states.load()?;
        let loaded_state = st.clone();

        // -- remote index ------------------------------------------------------
        let cache = self.states.load_cache();
        let (mut manifest, mver, fresh_cache) = self.fetch_manifest(cipher, cache).await?;
        if manifest.is_none() && cipher.is_none() && self.remote.head(CRYPTO_KEY).await?.is_some() {
            return Err(Error::Auth(NEEDS_PASSPHRASE.into()));
        }
        if let Some(c) = &fresh_cache
            && c.e_tag.is_some()
        {
            let _ = self.states.save_cache(c);
        }

        // -- local snapshot (picking up edits made by other programs first) ----
        let (root, stats) = {
            let l = lock(lib);
            (l.root().to_path_buf(), l.stat_snapshot())
        };
        let scan_root = root.clone();
        let scanned = blocking(move || library::scan(&scan_root, &stats)).await?;
        let (mut locals, local_folders, local_atts, held) = {
            let mut l = lock(lib);
            report.changes.merge(l.apply_scan(scanned)?);
            let locals: HashMap<String, (String, String)> = l
                .metas()
                .map(|m| (m.id.clone(), (m.path.clone(), m.hash.clone())))
                .collect();
            let held: Vec<String> = l.held_notes();
            let folders: BTreeSet<String> = l.folders().into_iter().collect();
            let atts: BTreeSet<String> = l.list_attachments()?.into_iter().collect();
            (locals, folders, atts, held)
        };

        // Bases only make sense for the same storage and the same notes folder.
        let root_key = root.to_string_lossy().into_owned();
        let same_bucket = match (&manifest, &st.bucket) {
            (Some(m), Some(b)) => &m.bucket == b,
            (None, None) => true,
            _ => false,
        };
        if !same_bucket || st.root.as_deref().is_some_and(|r| r != root_key) {
            st.notes.clear();
            st.folders = None;
            st.folder_colors = None;
            st.hidden_folders = None;
            st.pending_deletes.clear();
            st.purged.clear();
        }
        // Plain conflict copies of notes locked elsewhere stay on this device
        // until they are locked (see lock::hold_copy).
        for id in held {
            if !st.notes.contains_key(&id) {
                locals.remove(&id);
            }
        }

        // -- notes deleted for good stay deleted ------------------------------------
        // The storage can serve an old (authentic) index again, from before a
        // note was deleted for good; without its tombstone (or its base here)
        // the note would come back. A live entry that isn't newer than a
        // remembered tombstone (it doesn't include the deletion, nor is it an
        // edit made without knowing of it) is such an old copy: it counts as
        // the tombstone, which is written back so every device agrees.
        // Restoring, or editing on a device that hadn't seen the deletion,
        // makes a newer version, which goes through as before.
        let mut restated = false;
        if let Some(m) = manifest.as_mut() {
            let now = now_ms();
            st.remember_purged(&m.notes, now);
            for (id, e) in m.notes.iter_mut() {
                let Some(p) = st.purged.get(id) else {
                    continue;
                };
                if !e.purged && matches!(vv_cmp(&e.vv, &p.vv), VvOrd::Less | VvOrd::Equal) {
                    e.deleted = true;
                    e.purged = true;
                    e.vv = p.vv.clone();
                    // Fresh, so it lasts long enough for every device to see it.
                    e.updated = now;
                    restated = true;
                }
            }
        }
        let bucket = manifest
            .as_ref()
            .map(|m| m.bucket.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| ulid::Ulid::generate().to_string());

        // -- what needs loading ---------------------------------------------------
        let mut ids: BTreeSet<String> = locals.keys().cloned().collect();
        if let Some(m) = &manifest {
            ids.extend(m.notes.keys().cloned());
        }
        ids.extend(st.notes.keys().cloned());

        let mut fetch_ids = Vec::new();
        let mut local_ids = Vec::new();
        let mut base_texts: HashMap<String, Option<String>> = HashMap::new();
        for id in &ids {
            let l = locals.get(id);
            let b = st.notes.get(id);
            let r = manifest.as_ref().and_then(|m| m.notes.get(id));
            let l_same = matches!((l, b), (Some((lp, lh)), Some(b)) if same_version(lh, lp, &b.hash, &b.path));
            let r_same = matches!((r, b), (Some(r), Some(b)) if !r.purged && same_version(&r.hash, &r.path, &b.hash, &b.path));
            // Nothing to do: unchanged on both sides, or kept in Recently Deleted
            // here after the others erased it.
            let quiet =
                l_same && (r_same || b.is_some_and(|b| b.kept) && r.is_none_or(|r| r.purged));
            // A base whose text is missing or damaged counts as no base at all,
            // here (what to download) just as when deciding below.
            let b = match b {
                Some(b) if !quiet => {
                    let text = self.states.read_base(&b.hash);
                    let ok = text.is_some();
                    base_texts.insert(id.clone(), text);
                    ok.then_some(b)
                }
                other => other,
            };
            if let Some(r) = r.filter(|r| !r.purged) {
                let known =
                    l.is_some_and(|(_, lh)| *lh == r.hash) || b.is_some_and(|b| b.hash == r.hash);
                let older = b.is_some_and(|b| vv_cmp(&r.vv, &b.vv) == VvOrd::Less);
                if !known && !older {
                    // A name the storage can't take (from an older version, or
                    // made up): not fetched, so this note is skipped below.
                    if self.remote.valid_key(&self.note_key(id, &r.path)) {
                        fetch_ids.push((id.clone(), r.clone()));
                    } else {
                        report.left_out.push(r.path.clone());
                    }
                }
            }
            if l.is_some() && !quiet {
                local_ids.push(id.clone());
            }
        }

        let fetched: Vec<(String, Result<Fetched>)> = stream::iter(fetch_ids)
            .map(|(id, entry)| async move {
                let r = self.fetch_note(&id, &entry, cipher).await;
                (id, r)
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;
        let mut fetched_map: HashMap<String, Fetched> = HashMap::new();
        for (id, r) in fetched {
            fetched_map.insert(id, r?);
        }

        let mut local_texts: HashMap<String, String> = HashMap::new();
        let mut stale: HashSet<String> = HashSet::new();
        for chunk in local_ids.chunks(LOCK_CHUNK) {
            let l = lock(lib);
            for id in chunk {
                let expected = &locals[id].1;
                match l.read_raw(id) {
                    Ok(t) if content_hash(&t) == *expected => {
                        local_texts.insert(id.clone(), t);
                    }
                    _ => {
                        stale.insert(id.clone());
                    }
                }
            }
        }

        // -- decide ------------------------------------------------------------------
        let cx = Cx {
            me: st.device_id.clone(),
            device_name: if self.device_name.is_empty() {
                "another device".into()
            } else {
                self.device_name.clone()
            },
            now: now_ms(),
            date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            final_attempt,
            our_hashes: locals.values().map(|(_, h)| h.clone()).collect(),
            pending: self.states.load_pending(),
            encrypted: cipher.is_some(),
            keep: answers
                .iter()
                .filter(|(_, delete)| !**delete)
                .map(|(id, _)| id.clone())
                .collect(),
        };
        let mut plans: Vec<Plan> = Vec::new();
        for id in &ids {
            if stale.contains(id) {
                report.skipped += 1;
                continue;
            }
            // An id the storage can't take as a name (encrypted sync names
            // objects after it): left alone rather than stopping every sync.
            if cipher.is_some() && !self.remote.valid_key(&self.note_key(id, "")) {
                report.skipped += 1;
                if let Some((p, _)) = locals.get(id) {
                    report.left_out.push(p.clone());
                }
                continue;
            }
            let l = locals.get(id).map(|(p, h)| Loc {
                path: p.clone(),
                hash: h.clone(),
                text: local_texts.get(id).cloned(),
                synthetic: false,
            });
            let b = st.notes.get(id).map(|b| BaseInfo {
                base: b.clone(),
                text: base_texts.get(id).cloned().flatten(),
            });
            // Missing base text: we can't merge against it, so act as if there were no base.
            let b = b.filter(|bi| bi.text.is_some() || !base_texts.contains_key(id));
            let r = manifest
                .as_ref()
                .and_then(|m| m.notes.get(id))
                .map(|e| Rem {
                    entry: e.clone(),
                    fetched: fetched_map.get(id).cloned(),
                });
            let plan = resolve(&cx, id, l.as_ref(), b.as_ref(), r.as_ref());
            if plan.retry {
                return Ok(false);
            }
            if plan.skip {
                report.skipped += 1;
                continue;
            }
            if plan.after.is_empty() && plan.local.is_empty() {
                continue;
            }
            plans.push(plan);
        }

        // -- safety stop: many deletions wait for the user ------------------------------
        let undecided: Vec<&Plan> = plans
            .iter()
            .filter(|p| p.deletes.is_some() && answers.get(&p.id) != Some(&true))
            .collect();
        // Answered while this sync was running: decided by the next one.
        let late: BTreeSet<String> = {
            let a = lock(&self.answers);
            undecided
                .iter()
                .filter(|p| a.contains_key(&p.id))
                .map(|p| p.id.clone())
                .collect()
        };
        let vanished = undecided
            .iter()
            .filter(|p| p.deletes.as_ref().is_some_and(|d| d.device.is_none()))
            .count();
        let in_use = locals.values().filter(|(p, _)| !in_trash(p)).count() + vanished;
        let held: BTreeSet<String> = if too_many_deletions(undecided.len(), in_use) {
            undecided.iter().map(|p| p.id.clone()).collect()
        } else {
            late.clone()
        };
        let asked: Vec<&Plan> = undecided
            .into_iter()
            .filter(|p| held.contains(&p.id) && !late.contains(&p.id))
            .collect();
        let question = if !asked.is_empty() {
            let ids: BTreeSet<String> = asked.iter().map(|p| p.id.clone()).collect();
            let mut titles: Vec<String> = asked
                .iter()
                .filter_map(|p| p.deletes.as_ref().map(|d| d.title.clone()))
                .collect();
            titles.sort_by_key(|t| t.to_lowercase());
            titles.dedup();
            titles.truncate(5);
            let devices: BTreeSet<String> = asked
                .iter()
                .filter_map(|p| p.deletes.as_ref().and_then(|d| d.device.clone()))
                .filter(|d| !d.trim().is_empty())
                .collect();
            let token = content_hash(&ids.iter().cloned().collect::<Vec<_>>().join("\n"));
            Some((
                DeleteQuestion {
                    token,
                    count: ids.len(),
                    from_here: asked
                        .iter()
                        .filter(|p| p.deletes.as_ref().is_some_and(|d| d.device.is_none()))
                        .count(),
                    titles,
                    devices: devices.into_iter().take(3).collect(),
                },
                ids,
            ))
        } else {
            None
        };
        // Held back deletions change nothing here and nothing in the manifest
        // (like notes still being uploaded elsewhere); everything else goes on.
        plans.retain(|p| !held.contains(&p.id));
        match question {
            Some((q, ids)) => {
                *lock(&self.question) = Some((q.token.clone(), ids));
                report.question = Some(q);
            }
            None => {
                *lock(&self.question) = None;
                report.question = None;
            }
        }

        #[cfg(test)]
        if let Some(f) = tests::BEFORE_APPLY.with(|h| h.borrow_mut().take()) {
            f();
        }
        // -- local changes (short lock per chunk) ------------------------------------
        for chunk in plans.chunks_mut(LOCK_CHUNK) {
            let mut l = lock(lib);
            for plan in chunk {
                if plan.local.is_empty() {
                    continue;
                }
                // A note too big to be one (over 10 MB) is left where it is: writing
                // it would fail and stop every sync, and dropping it would spread as
                // a deletion.
                let too_big = plan.local.iter().any(|op| match op {
                    LocalOp::Write { text, .. } | LocalOp::Copy { text, .. } => {
                        text.len() as u64 > crate::library::MAX_NOTE_BYTES
                    }
                    LocalOp::Purge => false,
                });
                if too_big {
                    plan.cancelled = true;
                    report.skipped += 1;
                    continue;
                }
                if let Some(expect) = &plan.expect {
                    let current = l.get(&plan.id).map(|m| m.hash.clone());
                    // The file itself is read again too: another program (an editor,
                    // or a second Library on this folder such as the Android
                    // background job while the app is open) may have changed it
                    // since the scan, and this Library's list wouldn't know.
                    let on_disk = current
                        .as_ref()
                        .and_then(|_| l.read_raw(&plan.id).ok())
                        .map(|t| content_hash(&t));
                    if current != *expect || on_disk != current {
                        // Edited while we were syncing: leave it for the next round.
                        plan.cancelled = true;
                        report.skipped += 1;
                        continue;
                    }
                }
                for op in &plan.local {
                    match op {
                        LocalOp::Write { hint, text } => {
                            let m = l.write_raw(hint, text)?;
                            report.changes.changed.push(m.id);
                        }
                        LocalOp::Copy { id, hint, text } => {
                            if l.get(id).is_none_or(|m| m.hash != content_hash(text)) {
                                let m = l.write_raw(hint, text)?;
                                report.changes.changed.push(m.id);
                            }
                        }
                        LocalOp::Purge => {
                            l.purge(&plan.id)?;
                            report.changes.removed.push(plan.id.clone());
                        }
                    }
                }
            }
        }
        plans.retain(|p| !p.cancelled);
        for plan in &plans {
            match &plan.kind {
                Kind::Download => report.downloaded += 1,
                Kind::Merge => report.merged += 1,
                Kind::Conflict(title) => report.conflicts.push(title.clone()),
                Kind::Quiet | Kind::Upload | Kind::Purge => {}
            }
        }

        // -- folders -------------------------------------------------------------------
        let remote_folders: BTreeSet<String> = manifest
            .as_ref()
            .map(|m| m.folders.clone())
            .unwrap_or_default();
        let mut folders: BTreeSet<String> = match &st.folders {
            None => local_folders.union(&remote_folders).cloned().collect(),
            Some(base) => local_folders
                .iter()
                .filter(|f| remote_folders.contains(*f) || !base.contains(*f))
                .chain(remote_folders.iter().filter(|f| !base.contains(*f)))
                .cloned()
                .collect(),
        };
        {
            let mut l = lock(lib);
            let before: BTreeSet<String> = l.folders().into_iter().collect();
            for f in folders.difference(&before) {
                l.ensure_folder_path(f)?;
            }
            if let Some(base) = &st.folders {
                let mut gone: Vec<&String> = before
                    .iter()
                    .filter(|f| base.contains(*f) && !folders.contains(*f))
                    .collect();
                gone.sort_by_key(|f| std::cmp::Reverse(f.matches('/').count()));
                for f in gone {
                    let prefix = format!("{f}/");
                    let has_notes = l.metas().any(|m| {
                        m.deleted.is_none() && (m.folder == *f || m.folder.starts_with(&prefix))
                    });
                    let has_kept_sub = folders.iter().any(|k| k.starts_with(&prefix));
                    if !has_notes && !has_kept_sub {
                        l.delete_folder(f)?;
                    }
                }
            }
            let after: BTreeSet<String> = l.folders().into_iter().collect();
            if after != before {
                report.changes.folders_changed = true;
            }
            // Folders that still exist here (new ones from downloads, or ones that
            // couldn't be removed because they hold other files) stay listed.
            folders.extend(after);
        }

        // -- folder colours (after the folders, which take theirs along) ------------
        let remote_colors = manifest
            .as_ref()
            .and_then(|m| m.folder_colors.as_ref())
            .map(folder_colors::cleaned_synced)
            .unwrap_or_default();
        let (colors, synced_colors) = {
            let mut l = lock(lib);
            let local = l.folder_colors();
            let (merged, synced) =
                folder_colors::merge(&local, &remote_colors, st.folder_colors.as_ref());
            if merged != local {
                l.set_folder_colors(&merged)?;
                report.changes.folders_changed = true;
            }
            (merged, synced)
        };
        // -- folders hidden from All Notes (the same way) ----------------------------
        let remote_hidden = manifest
            .as_ref()
            .and_then(|m| m.hidden_folders.as_ref())
            .map(hidden_folders::cleaned_synced)
            .unwrap_or_default();
        let (hidden, synced_hidden) = {
            let mut l = lock(lib);
            let local = l.hidden_folders();
            let (merged, synced) =
                hidden_folders::merge(&local, &remote_hidden, st.hidden_folders.as_ref());
            if merged != local {
                l.set_hidden_folders(&merged)?;
                report.changes.folders_changed = true;
            }
            (merged, synced)
        };

        // -- attachments -------------------------------------------------------------
        let remote_atts: BTreeSet<String> = manifest
            .as_ref()
            .map(|m| m.attachments.clone())
            .unwrap_or_default();
        // Names the storage can't take are left out (not fatal).
        let (downloads, bad): (Vec<String>, Vec<String>) = remote_atts
            .difference(&local_atts)
            .cloned()
            .partition(|n| self.remote.valid_key(&self.att_key(n)));
        let uploads: Vec<String> = local_atts.difference(&remote_atts).cloned().collect();
        let (uploads, bad_up): (Vec<String>, Vec<String>) = uploads
            .into_iter()
            .partition(|n| self.remote.valid_key(&self.att_key(n)));
        for name in bad.into_iter().chain(bad_up) {
            report.skipped += 1;
            report.left_out.push(join(ATTACHMENTS_DIR, &name));
        }
        let got: Vec<Result<Option<Download>>> = stream::iter(downloads)
            .map(|name| async move {
                // Too big (over 200 MB) or gone: skipped, not fatal.
                let g = match self
                    .remote
                    .fetch(&self.att_key(&name), None, MAX_ATTACHMENT_BYTES)
                    .await?
                {
                    Fetch::Got(g) => g,
                    Fetch::TooBig | Fetch::Missing | Fetch::NotModified => return Ok(None),
                };
                let bytes = match cipher {
                    Some(c) => c.decrypt(&g.bytes, &att_aad(&name))?,
                    None => g.bytes,
                };
                Ok(Some((name, bytes)))
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;
        let mut got_tables = false;
        for item in got {
            if let Some((name, bytes)) = item? {
                // Bad names from the manifest are skipped, not fatal.
                if lock(lib).write_attachment(&name, &bytes).is_ok() {
                    // Windows: mark it as downloaded from the internet, so Office
                    // and Windows open it with the usual care (Protected View).
                    motw::mark_from_internet(&root.join(ATTACHMENTS_DIR).join(&name));
                    report.downloaded += 1;
                    got_tables |= crate::csvtext::is_table_name(&name);
                }
            }
        }
        if got_tables {
            // Notes written above were indexed before the CSV/TSV files they
            // link were here: index them again so search finds what's in the
            // tables. Best effort (otherwise the next scan does it).
            let _ = lock(lib).index_arrived_tables();
        }
        let att_dir = root.join(ATTACHMENTS_DIR);
        let att_dir = &att_dir;
        let sent: Vec<Result<Option<String>>> = stream::iter(uploads)
            .map(|name| async move {
                // Over 200 MB: the other devices wouldn't download it, so it stays here.
                let size = std::fs::metadata(att_dir.join(&name)).map_or(0, |m| m.len());
                if size > (MAX_ATTACHMENT_BYTES - 64 * 1024) as u64 {
                    return Ok(None);
                }
                let bytes = match lock(lib).read_attachment(&name) {
                    Ok(b) => b,
                    Err(_) => return Ok(None),
                };
                let bytes = match cipher {
                    Some(c) => c.encrypt(&bytes, &att_aad(&name))?,
                    None => bytes,
                };
                let _ = self
                    .remote
                    .put(&self.att_key(&name), bytes, PutMode::Overwrite)
                    .await?;
                Ok(Some(name))
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;
        let mut uploaded_atts = Vec::new();
        for item in sent {
            if let Some(name) = item? {
                report.uploaded += 1;
                uploaded_atts.push(name);
            }
        }

        // -- note uploads ------------------------------------------------------------
        let alloc = Mutex::new(PathAlloc::from_manifest(manifest.as_ref()));
        let upload_jobs: Vec<Upload> = plans
            .iter()
            .flat_map(|p| p.after.iter())
            .filter_map(|(_, a)| match a {
                After::Upload(u) => Some(u.clone()),
                _ => None,
            })
            .collect();
        if !upload_jobs.is_empty() {
            // Remember what we're about to upload, in case the manifest write never happens.
            let mut pending = cx.pending.clone();
            for u in &upload_jobs {
                let p = Pending {
                    hash: content_hash(&u.text),
                    vv: u.vv.clone(),
                };
                pending.insert(u.id.clone(), p);
            }
            self.states.save_pending(&pending)?;
        }
        let alloc_ref = &alloc;
        let results: Vec<(String, Result<(Entry, bool)>)> = stream::iter(upload_jobs)
            .map(|u| async move {
                let r = self.upload_note(&u, alloc_ref, cipher).await;
                (u.id.clone(), r)
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;
        let mut uploaded: HashMap<String, Entry> = HashMap::new();
        for (id, r) in results {
            let (entry, wrote) = r?;
            if wrote {
                report.uploaded += 1;
            }
            uploaded.insert(id, entry);
        }

        // -- new manifest --------------------------------------------------------------
        let mut m = manifest
            .clone()
            .unwrap_or_else(|| Manifest::new(bucket.clone()));
        // Encrypted storage is marked as 0.6+ (see `MANIFEST_VERSION`).
        m.version = if cipher.is_some() {
            ENCRYPTED_MANIFEST_VERSION
        } else {
            PLAIN_MANIFEST_VERSION
        };
        m.bucket = bucket.clone();
        let mut deletes: BTreeSet<String> = BTreeSet::new();
        for plan in &plans {
            for (id, a) in &plan.after {
                match a {
                    After::SetEntry { entry, .. } => {
                        m.notes.insert(id.clone(), entry.clone());
                    }
                    After::Upload(u) => {
                        let e = uploaded[&u.id].clone();
                        if let Some(prev) =
                            u.prev.as_ref().filter(|p| !p.purged && p.path != e.path)
                        {
                            deletes.insert(self.note_key(id, &prev.path));
                        }
                        m.notes.insert(id.clone(), e);
                    }
                    After::Tombstone { entry, .. } => {
                        deletes.insert(self.note_key(id, &entry.path));
                        m.notes.insert(id.clone(), entry.clone());
                    }
                    After::RemoveEntry => {
                        m.notes.remove(id);
                    }
                    After::SetBase { .. } | After::ForgetBase => {}
                }
            }
        }
        m.attachments.extend(uploaded_atts);
        for e in m.notes.values().filter(|e| !e.purged && !e.deleted) {
            let mut dir = dir_of(&e.path);
            while !dir.is_empty() && dir != TRASH_DIR {
                folders.insert(dir.to_string());
                dir = dir_of(dir);
            }
        }
        folders.retain(|f| !f.is_empty() && !f.split('/').any(crate::names::is_reserved_dir_name));
        m.folders = folders;
        if !(synced_colors.is_empty() && m.folder_colors.is_none()) {
            m.folder_colors = Some(synced_colors);
        }
        if !(synced_hidden.is_empty() && m.hidden_folders.is_none()) {
            m.hidden_folders = Some(synced_hidden);
        }
        m.expire_tombstones(cx.now);
        st.remember_purged(&m.notes, cx.now);

        if restated || manifest.as_ref() != Some(&m) {
            let json = serde_json::to_vec(&m).map_err(|e| Error::Other(e.to_string()))?;
            let bytes = match cipher {
                Some(c) => c.encrypt(&json, MANIFEST_AAD)?,
                None => json,
            };
            let mode = match (&manifest, mver) {
                (None, _) => PutMode::Create,
                (Some(_), Some(v)) if v.e_tag.is_some() || v.version.is_some() => {
                    PutMode::Update(v)
                }
                _ => PutMode::Overwrite,
            };
            match self.remote.put(self.manifest_key(), bytes, mode).await? {
                Ok(res) => {
                    let cache = ManifestCache {
                        e_tag: res.e_tag,
                        version: res.version,
                        manifest: m.clone(),
                    };
                    if cache.e_tag.is_some() {
                        let _ = self.states.save_cache(&cache);
                    } else {
                        self.states.clear_cache();
                    }
                }
                // Someone else wrote the manifest since we read it: start over.
                Err(_) => return Ok(false),
            }
        }

        // -- local state (only after the manifest is written) --------------------
        let mut replaced: BTreeSet<String> = BTreeSet::new();
        let mut base_files: Vec<(String, String)> = Vec::new();
        for plan in &plans {
            for (id, a) in &plan.after {
                let (new_base, text) = match a {
                    After::SetBase { base, text } => (Some(base.clone()), text.clone()),
                    After::SetEntry { entry, text } => (Some(base_of(entry)), text.clone()),
                    After::Upload(u) => {
                        let mut b = base_of(&uploaded[&u.id]);
                        b.absent = u.absent;
                        (Some(b), Some(u.text.clone()))
                    }
                    After::Tombstone { .. } | After::ForgetBase => (None, None),
                    After::RemoveEntry => continue,
                };
                if let Some(t) = text
                    && let Some(b) = &new_base
                    && content_hash(&t) == b.hash
                {
                    base_files.push((b.hash.clone(), t));
                }
                let old = match new_base {
                    Some(b) => st.notes.insert(id.clone(), b),
                    None => st.notes.remove(id),
                };
                if let Some(old) = old {
                    replaced.insert(old.hash);
                }
            }
        }
        // Base texts first (flushed to disk), then the state that refers to them.
        if !base_files.is_empty() {
            base_files.sort_by(|a, b| a.0.cmp(&b.0));
            base_files.dedup_by(|a, b| a.0 == b.0);
            let states = self.states.clone();
            blocking(move || states.write_bases(&base_files)).await??;
        }
        st.folders = Some(m.folders.clone());
        st.folder_colors = Some(colors);
        st.hidden_folders = Some(hidden);
        st.bucket = Some(bucket);
        st.root = Some(root_key);
        st.pending_deletes.extend(deletes);
        // Never delete something the manifest points at (on file-system backed
        // storage "Plan.md" and "plan.md" may be the same file).
        let fold = |k: &str| {
            if self.remote.case_insensitive() {
                k.to_lowercase()
            } else {
                k.to_string()
            }
        };
        let referenced: HashSet<String> = m
            .notes
            .iter()
            .filter(|(_, e)| !e.purged)
            .map(|(id, e)| fold(&self.note_key(id, &e.path)))
            .collect();
        st.pending_deletes
            .retain(|k| !referenced.contains(&fold(k)));
        if st != loaded_state {
            self.states.save(&st)?;
        }
        if !cx.pending.is_empty() || !uploaded.is_empty() {
            self.states.clear_pending();
        }
        if !st.pending_deletes.is_empty() {
            let mut done = Vec::new();
            for key in &st.pending_deletes {
                // A name the storage can't take was never stored: nothing to delete.
                if !self.remote.valid_key(key) || self.remote.delete(key).await.is_ok() {
                    done.push(key.clone());
                }
            }
            for k in done {
                st.pending_deletes.remove(&k);
            }
            self.states.save(&st)?;
        }
        self.states.remove_unreferenced(&st, &replaced);
        Ok(true)
    }
}

fn parse_header(bytes: &[u8]) -> Result<CryptoHeader> {
    serde_json::from_slice(bytes).map_err(|_| {
        Error::Remote("the encryption settings in the sync storage are damaged".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Runs once just before a sync writes its local changes (another
        /// program changing a file at the worst moment).
        pub(super) static BEFORE_APPLY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::RefCell::new(None) };
    }

    /// A note changed on disk by another program (or the Android background
    /// job's own Library) after the sync read it but before the sync writes the
    /// other device's version: the file is left alone and merged next time.
    #[tokio::test]
    async fn file_changed_just_before_the_download_is_written_is_kept() {
        let store = Arc::new(object_store::memory::InMemory::new());
        let (ta, tb) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (ea, eb) = (
            engine(&store, None, ta.path()),
            engine(&store, None, tb.path()),
        );
        let la = Mutex::new(Library::open_in_memory(ta.path().join("notes")).unwrap());
        let lb = Mutex::new(Library::open_in_memory(tb.path().join("notes")).unwrap());
        let plan = "# Plan\n\none\n\ntwo\n\nthree\n";
        let id = lock(&la).create("", plan).unwrap().id;
        ea.sync(&la).await.unwrap();
        eb.sync(&lb).await.unwrap();
        lock(&lb)
            .save_body(&id, "# Plan\n\nONE\n\ntwo\n\nthree\n")
            .unwrap();
        eb.sync(&lb).await.unwrap();

        let file = ta
            .path()
            .join("notes")
            .join(&lock(&la).get(&id).unwrap().path);
        let outside = lock(&la)
            .read_raw(&id)
            .unwrap()
            .replace("three", "THREE (elsewhere)");
        let write = (file.clone(), outside.clone());
        BEFORE_APPLY.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || std::fs::write(write.0, write.1).unwrap()))
        });
        let r = ea.sync(&la).await.unwrap();
        assert!(
            BEFORE_APPLY.with(|h| h.borrow().is_none()),
            "hook didn't run"
        );
        assert_eq!(r.downloaded, 0);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);

        for _ in 0..2 {
            ea.sync(&la).await.unwrap();
            eb.sync(&lb).await.unwrap();
        }
        let merged = "# Plan\n\nONE\n\ntwo\n\nTHREE (elsewhere)\n";
        assert_eq!(lock(&la).read(&id).unwrap().body, merged);
        assert_eq!(lock(&lb).read(&id).unwrap().body, merged);
    }

    #[test]
    fn path_alloc_keeps_unique_case_insensitive_names() {
        let mut a = PathAlloc::default();
        assert_eq!(a.claim("A", "Work", "Plan", None), "Work/Plan.md");
        assert_eq!(a.claim("B", "Work", "plan", None), "Work/plan 2.md");
        // Re-claiming keeps the current path while the title still matches.
        assert_eq!(
            a.claim("B", "Work", "plan", Some("Work/plan 2.md")),
            "Work/plan 2.md"
        );
        assert_eq!(a.claim("A", "Work", "", None), "Work/New Note.md");
        // A's old path is free again.
        assert_eq!(a.claim("C", "Work", "Plan", None), "Work/Plan.md");
        a.block("Ideas.md");
        assert_eq!(a.claim("D", "", "Ideas", None), "Ideas 2.md");
    }

    #[test]
    fn conflict_ids_are_deterministic_ulids() {
        let a = conflict_id("X", "h", 1_700_000_000_000);
        assert_eq!(a, conflict_id("X", "h", 1_700_000_000_000));
        assert_ne!(a, conflict_id("X", "h2", 1_700_000_000_000));
        assert_eq!(a.len(), 26);
        assert!(ulid::Ulid::from_string(&a).is_ok());
    }

    #[test]
    fn when_deletions_ask_first() {
        // 10 or fewer never ask.
        assert!(!too_many_deletions(10, 10));
        assert!(!too_many_deletions(0, 0));
        // More than 10, and more than a quarter of the notes in use.
        assert!(too_many_deletions(11, 43));
        assert!(!too_many_deletions(11, 44));
        assert!(too_many_deletions(20, 20));
        // More than 100 always ask.
        assert!(!too_many_deletions(100, 1000));
        assert!(too_many_deletions(101, 100_000));
    }

    const PASS: &str = "correct horse battery";

    fn cx(encrypted: bool, now: i64) -> Cx {
        Cx {
            me: "me".into(),
            device_name: "Laptop".into(),
            now,
            date: "2026-12-02".into(),
            final_attempt: false,
            our_hashes: HashSet::new(),
            pending: Default::default(),
            encrypted,
            keep: HashSet::new(),
        }
    }

    fn vv(pairs: &[(&str, u64)]) -> Vv {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    fn note_text(id: &str, body: &str) -> String {
        format!("---\nid: {id}\n---\n{body}")
    }

    #[test]
    fn sealed_notes_round_trip_and_older_objects_still_open() {
        let (_, c) = Cipher::create(PASS).unwrap();
        let text = note_text("N1", "# Hi\n");
        let v = vv(&[("a", 3)]);
        let sealed = seal_note(&c, "N1", &text, &v, "Work/Hi.md").unwrap();
        let (back, s) = open_note(&c, "N1", &sealed).unwrap();
        assert_eq!(back, text);
        assert_eq!(
            s,
            Some(Sealed {
                vv: v,
                path: "Work/Hi.md".into()
            })
        );
        // Bound to the note: another id can't open it.
        assert!(open_note(&c, "N2", &sealed).is_none());
        // Objects written before 0.6 (just the text) still open, without a version.
        let old = c.encrypt(text.as_bytes(), &note_aad("N1")).unwrap();
        assert_eq!(open_note(&c, "N1", &old), Some((text.clone(), None)));
        // An older app can't mistake a new object for an old one.
        assert!(c.decrypt(&sealed, &note_aad("N1")).is_err());
    }

    #[test]
    fn encrypted_objects_that_differ_from_the_manifest_are_taken_only_when_newer() {
        let now = 10 * IN_FLUX_MS;
        let text = note_text("N1", "# Newer\n");
        let entry = Entry {
            path: "Hi.md".into(),
            hash: content_hash(&note_text("N1", "# Manifest version\n")),
            vv: vv(&[("a", 2)]),
            ..Default::default()
        };
        let plan_for = |sealed: Option<Vv>, last_modified: i64, encrypted: bool| {
            let rem = Rem {
                entry: entry.clone(),
                fetched: Some(Fetched::Text {
                    text: text.clone(),
                    last_modified,
                    sealed: sealed.map(|vv| Sealed {
                        vv,
                        path: "Moved/Hi.md".into(),
                    }),
                }),
            };
            resolve(&cx(encrypted, now), "N1", None, None, Some(&rem))
        };
        let long_ago = now - 2 * IN_FLUX_MS;
        // Older or the same version as the manifest: an old copy, refused.
        assert!(plan_for(Some(vv(&[("a", 1)])), long_ago, true).skip);
        assert!(plan_for(Some(vv(&[("a", 2)])), long_ago, true).skip);
        // Written before 0.6 (no version inside): refused too, however old.
        assert!(plan_for(None, long_ago, true).skip);
        assert!(plan_for(None, 0, true).skip);
        // Newer (or written alongside) and not just being uploaded: taken,
        // with its own version and folder.
        for newer in [vv(&[("a", 3)]), vv(&[("a", 1), ("b", 1)])] {
            let p = plan_for(Some(newer.clone()), long_ago, true);
            assert!(!p.skip);
            assert!(matches!(
                &p.local[..],
                [LocalOp::Write { hint, text: t }] if hint == "Moved/Hi.md" && *t == text
            ));
            assert!(p.after.iter().any(|(_, a)| matches!(
                a,
                After::SetEntry { entry, .. } if entry.hash == content_hash(&text) && vv_cmp(&entry.vv, &newer) != VvOrd::Less
            )));
        }
        // Just written: wait for the other device to finish.
        assert!(plan_for(Some(vv(&[("a", 3)])), now - 1000, true).skip);
        // Plain storage keeps its old rules (there's nothing to authenticate).
        assert!(!plan_for(None, long_ago, false).skip);
    }

    #[test]
    fn missing_texts_skip_instead_of_crashing() {
        // A remote version we'd have to download but whose text isn't loaded.
        let entry = Entry {
            path: "Hi.md".into(),
            hash: "0123456789abcdef0123456789abcdef".into(),
            vv: vv(&[("a", 2)]),
            ..Default::default()
        };
        let rem = Rem {
            entry: entry.clone(),
            fetched: None,
        };
        let p = resolve(&cx(false, 0), "N1", None, None, Some(&rem));
        assert!(p.skip);
        // Local version without its text, remote changed too.
        let loc = Loc {
            path: "Hi.md".into(),
            hash: "fedcba9876543210fedcba9876543210".into(),
            text: None,
            synthetic: false,
        };
        let p = resolve(&cx(false, 0), "N1", Some(&loc), None, Some(&rem));
        assert!(p.skip);
    }

    fn engine(
        store: &Arc<object_store::memory::InMemory>,
        pass: Option<&str>,
        dir: &std::path::Path,
    ) -> SyncEngine {
        SyncEngine::new(
            SyncConfig {
                backend: BackendConfig::Memory(store.clone()),
                device_name: "T".into(),
                passphrase: pass.map(Into::into),
            },
            dir.join("state"),
        )
        .unwrap()
    }

    async fn put(store: &object_store::memory::InMemory, key: &str, bytes: Vec<u8>) {
        use object_store::ObjectStoreExt;
        store
            .put(&object_store::path::Path::from(key), bytes.into())
            .await
            .unwrap();
    }

    async fn get(store: &object_store::memory::InMemory, key: &str) -> Vec<u8> {
        use object_store::ObjectStoreExt;
        store
            .get(&object_store::path::Path::from(key))
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .to_vec()
    }

    #[tokio::test]
    async fn storage_set_up_with_a_short_passphrase_keeps_working() {
        let store = Arc::new(object_store::memory::InMemory::new());
        // Set up by an older version, whose minimum was 8 characters.
        let (header, _) = Cipher::create("eight ch").unwrap();
        put(&store, CRYPTO_KEY, serde_json::to_vec(&header).unwrap()).await;

        let tmp = tempfile::tempdir().unwrap();
        let e = engine(&store, Some("eight ch"), tmp.path());
        e.check_new_passphrase().await.unwrap();
        e.test_connection().await.unwrap();
        let lib = Mutex::new(Library::open_in_memory(tmp.path().join("notes")).unwrap());
        lib.lock().unwrap().create("", "# Hello\n").unwrap();
        e.sync(&lib).await.unwrap();
        // A second device with the same passphrase gets the note.
        let tmp2 = tempfile::tempdir().unwrap();
        let e2 = engine(&store, Some("eight ch"), tmp2.path());
        let lib2 = Mutex::new(Library::open_in_memory(tmp2.path().join("notes")).unwrap());
        e2.sync(&lib2).await.unwrap();
        assert_eq!(lib2.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn wrong_passphrase_is_not_derived_again_on_every_sync() {
        let store = Arc::new(object_store::memory::InMemory::new());
        let (header, _) = Cipher::create(PASS).unwrap();
        put(&store, CRYPTO_KEY, serde_json::to_vec(&header).unwrap()).await;
        let tmp = tempfile::tempdir().unwrap();
        let e = engine(&store, Some("not the passphrase"), tmp.path());
        let lib = Mutex::new(Library::open_in_memory(tmp.path().join("notes")).unwrap());
        assert!(matches!(e.sync(&lib).await, Err(Error::Auth(_))));
        assert!(lock(&e.cipher_failed).is_some(), "remembered");
        let started = std::time::Instant::now();
        assert!(matches!(e.sync(&lib).await, Err(Error::Auth(_))));
        assert!(matches!(e.test_connection().await, Err(Error::Auth(_))));
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
        // New settings in the storage (say, set up again): tried again.
        let (other, _) = Cipher::create("not the passphrase").unwrap();
        put(&store, CRYPTO_KEY, serde_json::to_vec(&other).unwrap()).await;
        e.sync(&lib).await.unwrap();
    }

    #[tokio::test]
    async fn encrypted_storage_from_0_5_is_read_and_then_marked_for_0_6() {
        let store = Arc::new(object_store::memory::InMemory::new());
        let (header, c) = Cipher::create(PASS).unwrap();
        put(&store, CRYPTO_KEY, serde_json::to_vec(&header).unwrap()).await;
        // A note as 0.5 wrote it: plain text in the encryption, a version 1 index.
        let tmp0 = tempfile::tempdir().unwrap();
        let text = {
            let mut l = Library::open_in_memory(tmp0.path().join("notes")).unwrap();
            let id = l.create("Work", "# From 0.5\n\nhello\n").unwrap().id;
            (id.clone(), l.read_raw(&id).unwrap())
        };
        let (id, text) = text;
        put(
            &store,
            &format!(".notter/e/{id}"),
            c.encrypt(text.as_bytes(), &note_aad(&id)).unwrap(),
        )
        .await;
        let mut m = Manifest::new("BUCKET".into());
        m.notes.insert(
            id.clone(),
            Entry {
                path: "Work/From 0.5.md".into(),
                hash: content_hash(&text),
                vv: vv(&[("old", 1)]),
                ..Default::default()
            },
        );
        assert_eq!(m.version, 1);
        put(
            &store,
            MANIFEST_ENC_KEY,
            c.encrypt(&serde_json::to_vec(&m).unwrap(), MANIFEST_AAD)
                .unwrap(),
        )
        .await;

        let tmp = tempfile::tempdir().unwrap();
        let e = engine(&store, Some(PASS), tmp.path());
        let lib = Mutex::new(Library::open_in_memory(tmp.path().join("notes")).unwrap());
        e.sync(&lib).await.unwrap();
        {
            let l = lib.lock().unwrap();
            assert_eq!(l.read_raw(&id).unwrap(), text);
            assert_eq!(l.get(&id).unwrap().path, "Work/From 0.5.md");
        }
        // The index is now marked as needing 0.6, so a 0.5 device stops with
        // "update the app" instead of misreading the new note objects.
        let plain = c
            .decrypt(&get(&store, MANIFEST_ENC_KEY).await, MANIFEST_AAD)
            .unwrap();
        let m: Manifest = serde_json::from_slice(&plain).unwrap();
        assert_eq!(m.version, 2);
        assert!(m.version > 1, "0.5 refuses anything above 1");
        // Its old object is left as it is (still valid: it matches the index).
        assert_eq!(
            open_note(&c, &id, &get(&store, &format!(".notter/e/{id}")).await),
            Some((text, None))
        );
    }

    #[test]
    fn engine_future_is_send() {
        fn assert_send<T: Send>(_: &T) {}
        let tmp = tempfile::tempdir().unwrap();
        let engine = SyncEngine::new(
            SyncConfig {
                backend: BackendConfig::Memory(Arc::new(object_store::memory::InMemory::new())),
                device_name: "T".into(),
                passphrase: None,
            },
            tmp.path().join("state"),
        )
        .unwrap();
        let lib = Mutex::new(Library::open_in_memory(tmp.path().join("notes")).unwrap());
        let fut = engine.sync(&lib);
        assert_send(&fut);
        let fut2 = engine.test_connection();
        assert_send(&fut2);
    }
}
