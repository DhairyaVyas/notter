//! Local sync state, kept in the app's data folder (never in the notes folder).
//!
//! ```text
//! <state_dir>/sync-state.json      ids -> base (hash, remote path, version vector), folders, …
//! <state_dir>/manifest-cache.json  last manifest seen (for conditional GETs)
//! <state_dir>/base/<hash>          full text of each note as of the last sync (content-addressed)
//! ```
//!
//! Base texts are written before the state file that references them, and the
//! state file is replaced atomically, so a crash at any point leaves a
//! consistent (possibly older) state behind.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::manifest::{Manifest, Vv};
use crate::library::atomic_write;
use crate::{Error, Result};

const STATE_FILE: &str = "sync-state.json";
const CACHE_FILE: &str = "manifest-cache.json";
const PENDING_FILE: &str = "pending-uploads.json";
const BASE_DIR: &str = "base";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Base {
    /// Content hash of the base text (equal to the remote entry's hash at the last sync).
    pub hash: String,
    /// Remote (logical) path at the last sync.
    pub path: String,
    pub vv: Vv,
    /// Deleted outside the app here (and sent to the others as a move to
    /// Recently Deleted): don't bring it back unless it changes remotely.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub absent: bool,
    /// Another device deleted this note for good while it was still in use
    /// here, so it was moved to Recently Deleted here instead of being erased.
    /// It stays there quietly (not sent back to the others) unless it's
    /// restored or edited, which brings it back everywhere.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SyncState {
    #[serde(default)]
    pub version: u32,
    /// Random id of this device (keys of version vectors).
    pub device_id: String,
    /// Id of the sync storage the bases belong to.
    #[serde(default)]
    pub bucket: Option<String>,
    /// Notes folder the bases belong to.
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub notes: BTreeMap<String, Base>,
    /// Folder list as of the last sync (`None` before the first one).
    #[serde(default)]
    pub folders: Option<BTreeSet<String>>,
    /// Folder colours as of the last sync (`None` before the first one).
    #[serde(default)]
    pub folder_colors: Option<crate::folder_colors::FolderColors>,
    /// Folders hidden from All Notes as of the last sync (`None` before the first one).
    #[serde(default)]
    pub hidden_folders: Option<crate::hidden_folders::HiddenFolders>,
    /// Remote objects to delete once nothing references them any more.
    #[serde(default)]
    pub pending_deletes: BTreeSet<String>,
    /// Notes deleted for good (seen as tombstones), remembered after the
    /// storage forgets them: an old index served again (a storage that keeps
    /// old copies) can't bring them back. See [`SyncState::remember_purged`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub purged: BTreeMap<String, Purged>,
}

/// A note deleted for good: its tombstone's version vector and when.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Purged {
    pub vv: Vv,
    /// When the tombstone was written (ms).
    pub at: i64,
}

/// Purged notes are remembered this long (much longer than the storage keeps
/// tombstones, see `manifest::TOMBSTONE_MS`)…
pub const PURGED_KEEP_MS: i64 = 2 * 365 * 24 * 60 * 60 * 1000;
/// …and at most this many (the oldest go first).
pub const MAX_PURGED: usize = 20_000;

impl SyncState {
    /// Remembers the tombstones among `entries` (id, entry), then forgets
    /// what is older than [`PURGED_KEEP_MS`] or over [`MAX_PURGED`].
    pub fn remember_purged<'a>(
        &mut self,
        entries: impl IntoIterator<Item = (&'a String, &'a super::manifest::Entry)>,
        now: i64,
    ) {
        for (id, e) in entries.into_iter().filter(|(_, e)| e.purged) {
            let p = self.purged.entry(id.clone()).or_insert_with(|| Purged {
                vv: Vv::new(),
                at: e.updated,
            });
            p.vv = super::manifest::vv_join(&p.vv, &e.vv);
            p.at = p.at.max(e.updated);
        }
        self.purged.retain(|_, p| p.at >= now - PURGED_KEEP_MS);
        if self.purged.len() > MAX_PURGED {
            let mut ats: Vec<i64> = self.purged.values().map(|p| p.at).collect();
            ats.sort_unstable();
            let cut = ats[self.purged.len() - MAX_PURGED];
            self.purged.retain(|_, p| p.at >= cut);
            // Ties at the cut: drop the extra ones (by id, to be stable).
            while self.purged.len() > MAX_PURGED {
                let id = self
                    .purged
                    .iter()
                    .filter(|(_, p)| p.at == cut)
                    .map(|(id, _)| id.clone())
                    .next()
                    .expect("over the cap means some at the cut");
                self.purged.remove(&id);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestCache {
    pub e_tag: Option<String>,
    pub version: Option<String>,
    pub manifest: Manifest,
}

/// A note version uploaded by a sync whose manifest write may not have
/// happened (lets the next sync recognise the object as its own).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    pub hash: String,
    pub vv: Vv,
}

pub fn new_device_id() -> String {
    // The random part of a ULID: 80 bits, plenty for a handful of devices.
    ulid::Ulid::generate().to_string()[10..].to_lowercase()
}

#[derive(Clone)]
pub struct StateStore {
    dir: PathBuf,
}

/// Base files are named by content hash (32 lowercase hex characters); anything
/// else (a damaged state file, a strange value from the sync storage) never
/// becomes a file name.
fn valid_hash(hash: &str) -> bool {
    hash.len() == 32 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl StateStore {
    pub fn new(dir: PathBuf) -> Self {
        StateStore { dir }
    }

    pub fn load(&self) -> Result<SyncState> {
        let path = self.dir.join(STATE_FILE);
        match fs::read(&path) {
            Ok(bytes) => {
                let mut st: SyncState = serde_json::from_slice(&bytes).map_err(|e| {
                    Error::Invalid(format!(
                        "sync state file is damaged ({e}): {}",
                        path.display()
                    ))
                })?;
                if st.device_id.is_empty() {
                    st.device_id = new_device_id();
                }
                Ok(st)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SyncState {
                version: 1,
                device_id: new_device_id(),
                ..Default::default()
            }),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, st: &SyncState) -> Result<()> {
        let json = serde_json::to_vec(st).map_err(|e| Error::Other(e.to_string()))?;
        atomic_write(&self.dir.join(STATE_FILE), &json)?;
        Ok(())
    }

    pub fn load_cache(&self) -> Option<ManifestCache> {
        let bytes = fs::read(self.dir.join(CACHE_FILE)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn save_cache(&self, cache: &ManifestCache) -> Result<()> {
        let json = serde_json::to_vec(cache).map_err(|e| Error::Other(e.to_string()))?;
        atomic_write(&self.dir.join(CACHE_FILE), &json)?;
        Ok(())
    }

    pub fn clear_cache(&self) {
        let _ = fs::remove_file(self.dir.join(CACHE_FILE));
    }

    pub fn load_pending(&self) -> BTreeMap<String, Pending> {
        fs::read(self.dir.join(PENDING_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save_pending(&self, pending: &BTreeMap<String, Pending>) -> Result<()> {
        let json = serde_json::to_vec(pending).map_err(|e| Error::Other(e.to_string()))?;
        atomic_write(&self.dir.join(PENDING_FILE), &json)?;
        Ok(())
    }

    pub fn clear_pending(&self) {
        let _ = fs::remove_file(self.dir.join(PENDING_FILE));
    }

    fn base_path(&self, hash: &str) -> PathBuf {
        self.dir.join(BASE_DIR).join(hash)
    }

    /// The base text with this hash, if it's there and intact. A missing or
    /// damaged file (a crash, a full disk) just means "no base": the note is
    /// then merged as if it had none (both versions kept), never a crash.
    pub fn read_base(&self, hash: &str) -> Option<String> {
        if !valid_hash(hash) {
            return None;
        }
        let path = self.base_path(hash);
        if fs::metadata(&path).ok()?.len() > crate::library::MAX_NOTE_BYTES {
            return None;
        }
        let text = fs::read_to_string(path).ok()?;
        // Only trust it if it is what it claims to be.
        (super::content_hash(&text) == hash).then_some(text)
    }

    /// Stores a base text, flushed to disk before it gets its real name (so a
    /// crash or power cut leaves either no file or a complete one).
    pub fn write_base(&self, hash: &str, text: &str) -> Result<()> {
        if !valid_hash(hash) {
            return Err(Error::Invalid(format!("not a content hash: {hash:?}")));
        }
        let path = self.base_path(hash);
        if path.exists() {
            return Ok(());
        }
        let dir = self.dir.join(BASE_DIR);
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{hash}.{}.tmp", ulid::Ulid::generate()));
        let written = (|| -> std::io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()
        })();
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            if !path.exists() {
                return Err(e.into());
            }
        }
        Ok(())
    }

    /// Stores many base texts, several at a time (each one is flushed to disk,
    /// which is slow one by one on a first sync of thousands of notes).
    pub fn write_bases(&self, items: &[(String, String)]) -> Result<()> {
        const WORKERS: usize = 8;
        if items.len() < 2 * WORKERS {
            for (hash, text) in items {
                self.write_base(hash, text)?;
            }
            return Ok(());
        }
        let per = items.len().div_ceil(WORKERS);
        std::thread::scope(|s| {
            let jobs: Vec<_> = items
                .chunks(per)
                .map(|chunk| {
                    s.spawn(move || -> Result<()> {
                        for (hash, text) in chunk {
                            self.write_base(hash, text)?;
                        }
                        Ok(())
                    })
                })
                .collect();
            jobs.into_iter().try_for_each(|j| {
                j.join()
                    .unwrap_or_else(|_| Err(Error::Other("saving the sync state failed".into())))
            })
        })
    }

    /// Removes base texts that the state no longer references.
    pub fn remove_unreferenced(&self, st: &SyncState, candidates: &BTreeSet<String>) {
        let used: BTreeSet<&str> = st.notes.values().map(|b| b.hash.as_str()).collect();
        for h in candidates {
            if valid_hash(h) && !used.contains(h.as_str()) {
                let _ = fs::remove_file(self.base_path(h));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::content_hash;

    #[test]
    fn purged_notes_are_remembered_for_a_while_and_capped() {
        use super::super::manifest::Entry;
        let now = 1_000 * PURGED_KEEP_MS;
        let tomb = |vv: u64, updated: i64| Entry {
            purged: true,
            deleted: true,
            updated,
            vv: [("a".to_string(), vv)].into_iter().collect(),
            ..Default::default()
        };
        let mut st = SyncState::default();
        let notes: BTreeMap<String, Entry> = [
            ("X".to_string(), tomb(3, now - 10)),
            ("Live".to_string(), Entry::default()),
            ("Old".to_string(), tomb(1, now - PURGED_KEEP_MS - 1)),
        ]
        .into_iter()
        .collect();
        st.remember_purged(&notes, now);
        assert_eq!(st.purged.keys().collect::<Vec<_>>(), vec!["X"]);
        // Seen again with a newer deletion: joined, dated by the newest.
        let again: BTreeMap<String, Entry> =
            [("X".to_string(), tomb(5, now))].into_iter().collect();
        st.remember_purged(&again, now);
        assert_eq!(st.purged["X"].vv["a"], 5);
        assert_eq!(st.purged["X"].at, now);
        // Over the cap: the oldest go.
        let many: BTreeMap<String, Entry> = (0..MAX_PURGED + 10)
            .map(|i| (format!("N{i:06}"), tomb(1, now - 1_000_000 + i as i64)))
            .collect();
        st.remember_purged(&many, now);
        assert_eq!(st.purged.len(), MAX_PURGED);
        assert!(st.purged.contains_key("X"), "the newest stays");
        assert!(!st.purged.contains_key("N000000"));
        // Not written at all while there are none (older versions read the file too).
        let json = serde_json::to_string(&SyncState::default()).unwrap();
        assert!(!json.contains("purged"));
    }

    #[test]
    fn base_files_are_checked_and_never_named_by_strange_values() {
        let tmp = tempfile::tempdir().unwrap();
        let s = StateStore::new(tmp.path().to_path_buf());
        let text = "---\nid: X\n---\n# Hi\n";
        let h = content_hash(text);
        s.write_base(&h, text).unwrap();
        assert_eq!(s.read_base(&h).as_deref(), Some(text));
        // No temporary files left behind.
        assert_eq!(fs::read_dir(tmp.path().join(BASE_DIR)).unwrap().count(), 1);

        // Damaged on disk: treated as missing.
        fs::write(tmp.path().join(BASE_DIR).join(&h), "damaged").unwrap();
        assert_eq!(s.read_base(&h), None);

        // A hash that isn't one never becomes a path.
        fs::write(tmp.path().join("outside"), "keep").unwrap();
        for bad in [
            "../outside",
            "..",
            "",
            "ABCDEF0123456789ABCDEF0123456789",
            "g123",
        ] {
            assert!(!valid_hash(bad));
            assert_eq!(s.read_base(bad), None);
            assert!(s.write_base(bad, "x").is_err());
        }
        let st = SyncState::default();
        s.remove_unreferenced(&st, &["../../outside".to_string()].into());
        assert!(tmp.path().join("outside").exists());
    }

    #[test]
    fn many_base_files_are_written_together() {
        let tmp = tempfile::tempdir().unwrap();
        let s = StateStore::new(tmp.path().to_path_buf());
        let items: Vec<(String, String)> = (0..100)
            .map(|i| {
                let t = format!("note {i}\n");
                (content_hash(&t), t)
            })
            .collect();
        s.write_bases(&items).unwrap();
        for (h, t) in &items {
            assert_eq!(s.read_base(h).as_deref(), Some(t.as_str()));
        }
    }
}
