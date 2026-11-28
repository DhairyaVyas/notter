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
    /// Remote objects to delete once nothing references them any more.
    #[serde(default)]
    pub pending_deletes: BTreeSet<String>,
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

pub struct StateStore {
    dir: PathBuf,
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

    pub fn read_base(&self, hash: &str) -> Option<String> {
        let text = fs::read_to_string(self.base_path(hash)).ok()?;
        // Only trust it if it is what it claims to be.
        (super::content_hash(&text) == hash).then_some(text)
    }

    /// Stores a base text. No fsync (a first sync may write thousands): a file
    /// damaged by a crash fails the hash check in [`StateStore::read_base`] and
    /// that note is then merged as if it had no base (both versions kept).
    pub fn write_base(&self, hash: &str, text: &str) -> Result<()> {
        let path = self.base_path(hash);
        if path.exists() {
            return Ok(());
        }
        let dir = self.dir.join(BASE_DIR);
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{hash}.{}.tmp", ulid::Ulid::generate()));
        fs::write(&tmp, text.as_bytes())?;
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            if !path.exists() {
                return Err(e.into());
            }
        }
        Ok(())
    }

    /// Removes base texts that the state no longer references.
    pub fn remove_unreferenced(&self, st: &SyncState, candidates: &BTreeSet<String>) {
        let used: BTreeSet<&str> = st.notes.values().map(|b| b.hash.as_str()).collect();
        for h in candidates {
            if !used.contains(h.as_str()) {
                let _ = fs::remove_file(self.base_path(h));
            }
        }
    }
}
