//! The small index stored next to the notes in the bucket.
//!
//! ```json
//! {
//!   "version": 1,
//!   "bucket": "01JF…",                // random id of this sync storage
//!   "notes": {
//!     "01JD…": { "path": "Work/Plan.md", "hash": "…", "updated": 1764322260000,
//!                "device": "Laptop", "deleted": false, "purged": false,
//!                "vv": { "k3f9x2a7q1zm": 3 } }
//!   },
//!   "attachments": ["01jd….png"],
//!   "folders": ["Work", "Work/Old"],
//!   "folderColors": { "Work": "#e5484d", "Old": null },
//!   "hiddenFolders": { "Archive": true, "Old": null }
//! }
//! ```
//!
//! `hash` is the content hash of the whole note file (same as `NoteMeta::hash`).
//! `vv` is a version vector (device id -> number of edits that device made); it
//! tells "newer than what I have" apart from "written without seeing my edits",
//! which matters on storage without conditional writes (WebDAV).
//! `purged` entries are tombstones of permanently deleted notes, kept ~60 days.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The newest manifest format this version understands.
///
/// * 1: plain storage (all versions), and encrypted storage written by 0.5 or
///   older (note objects hold just the note text).
/// * 2: encrypted storage written by 0.6 or newer: note objects also carry
///   their own version vector inside the encryption, so an old copy served
///   again by the storage is recognised and refused. Older apps stop with
///   "written by a newer version of Notter, update the app" instead of
///   misreading the new objects.
pub const MANIFEST_VERSION: u32 = 2;
pub const PLAIN_MANIFEST_VERSION: u32 = 1;
pub const ENCRYPTED_MANIFEST_VERSION: u32 = 2;

/// How long tombstones of permanently deleted notes are kept.
pub const TOMBSTONE_MS: i64 = 60 * 24 * 60 * 60 * 1000;

/// Device id -> counter.
pub type Vv = BTreeMap<String, u64>;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub version: u32,
    #[serde(default)]
    pub bucket: String,
    #[serde(default)]
    pub notes: BTreeMap<String, Entry>,
    #[serde(default)]
    pub attachments: BTreeSet<String>,
    #[serde(default)]
    pub folders: BTreeSet<String>,
    /// Folder icon colours (0.6.1+), `null` = removed (see
    /// `folder_colors::SyncedColors`). `None` = not known: no device with colours
    /// has synced yet, or an older version rewrote the index without them.
    #[serde(
        default,
        rename = "folderColors",
        skip_serializing_if = "Option::is_none"
    )]
    pub folder_colors: Option<crate::folder_colors::SyncedColors>,
    /// Folders hidden from All Notes (0.6.2+), same rules as `folder_colors`
    /// (`true` = hidden, `null` = shown again; see `hidden_folders`).
    #[serde(
        default,
        rename = "hiddenFolders",
        skip_serializing_if = "Option::is_none"
    )]
    pub hidden_folders: Option<crate::hidden_folders::SyncedHidden>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// Path of the note file relative to the notes folder (logical path; in
    /// encrypted mode the object itself lives at `.notter/e/<id>`).
    pub path: String,
    pub hash: String,
    #[serde(default)]
    pub updated: i64,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub purged: bool,
    #[serde(default)]
    pub vv: Vv,
}

/// How two version vectors relate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VvOrd {
    Equal,
    /// The first is strictly older (the second has seen everything it has).
    Less,
    /// The first is strictly newer.
    Greater,
    Concurrent,
}

pub fn vv_cmp(a: &Vv, b: &Vv) -> VvOrd {
    let mut a_more = false;
    let mut b_more = false;
    for k in a.keys().chain(b.keys()) {
        let x = a.get(k).copied().unwrap_or(0);
        let y = b.get(k).copied().unwrap_or(0);
        a_more |= x > y;
        b_more |= y > x;
    }
    match (a_more, b_more) {
        (false, false) => VvOrd::Equal,
        (true, false) => VvOrd::Greater,
        (false, true) => VvOrd::Less,
        (true, true) => VvOrd::Concurrent,
    }
}

pub fn vv_join(a: &Vv, b: &Vv) -> Vv {
    let mut out = a.clone();
    for (k, v) in b {
        let e = out.entry(k.clone()).or_insert(0);
        *e = (*e).max(*v);
    }
    out
}

pub fn vv_bump(v: &Vv, me: &str) -> Vv {
    let mut out = v.clone();
    *out.entry(me.to_string()).or_insert(0) += 1;
    out
}

impl Manifest {
    pub fn new(bucket: String) -> Self {
        Manifest {
            version: PLAIN_MANIFEST_VERSION,
            bucket,
            ..Default::default()
        }
    }

    /// Drops tombstones older than [`TOMBSTONE_MS`].
    pub fn expire_tombstones(&mut self, now: i64) {
        self.notes
            .retain(|_, e| !(e.purged && e.updated < now - TOMBSTONE_MS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vv(pairs: &[(&str, u64)]) -> Vv {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn version_vectors() {
        assert_eq!(vv_cmp(&vv(&[]), &vv(&[])), VvOrd::Equal);
        assert_eq!(vv_cmp(&vv(&[("a", 1)]), &vv(&[])), VvOrd::Greater);
        assert_eq!(vv_cmp(&vv(&[("a", 1)]), &vv(&[("a", 2)])), VvOrd::Less);
        assert_eq!(
            vv_cmp(&vv(&[("a", 2), ("b", 1)]), &vv(&[("a", 1), ("b", 2)])),
            VvOrd::Concurrent
        );
        assert_eq!(
            vv_join(&vv(&[("a", 2)]), &vv(&[("a", 1), ("b", 2)])),
            vv(&[("a", 2), ("b", 2)])
        );
        assert_eq!(vv_bump(&vv(&[("a", 2)]), "a"), vv(&[("a", 3)]));
    }

    #[test]
    fn manifest_json_roundtrip_and_defaults() {
        let m: Manifest =
            serde_json::from_str(r#"{"version":1,"notes":{"X":{"path":"a.md","hash":"h"}}}"#)
                .unwrap();
        assert_eq!(m.notes["X"].path, "a.md");
        assert!(!m.notes["X"].purged);
        let back: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }
}
