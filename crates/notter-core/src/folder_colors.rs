//! Folder icon colours, kept with the notes (`<notes folder>/.notter/folder-colors.json`)
//! so they follow the folder to every device: Notter's sync carries them in its
//! index (see `sync`), and a notes folder synced by Dropbox, OneDrive or iCloud
//! takes the file along. Before 0.6.1 they were a setting of each device.
//!
//! ```json
//! { "Work": "#e5484d", "Work/Meetings": "#0090ff" }
//! ```
//!
//! The file can be changed by other programs and arrives from other devices, so
//! everything read is checked: folder paths as Notter writes them, colours only
//! as `#rrggbb`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::library::{atomic_write, clean_folder};

/// Folder path -> colour (`#rrggbb`).
pub type FolderColors = BTreeMap<String, String>;

const DIR: &str = ".notter";
const FILE: &str = "folder-colors.json";
/// More folders than anyone colours by hand; keeps a strange file small.
const MAX_ENTRIES: usize = 5_000;
const MAX_FILE_BYTES: u64 = 1024 * 1024;

pub fn file_path(root: &Path) -> PathBuf {
    root.join(DIR).join(FILE)
}

/// `#rrggbb` (any case), stored in lower case.
pub fn clean_color(color: &str) -> Option<String> {
    let hex = color.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// A folder path as Notter writes it ("Work/Meetings"), or `None`.
pub fn clean_path(path: &str) -> Option<String> {
    let clean = clean_folder(path);
    (!clean.is_empty() && clean == path && path.len() <= 1024).then_some(clean)
}

/// Only valid entries, at most `MAX_ENTRIES`.
pub fn cleaned(map: &FolderColors) -> FolderColors {
    map.iter()
        .filter_map(|(path, color)| Some((clean_path(path)?, clean_color(color)?)))
        .take(MAX_ENTRIES)
        .collect()
}

/// The colours saved in this notes folder (empty if there are none, or the file
/// can't be read).
pub fn load(root: &Path) -> FolderColors {
    let path = file_path(root);
    let Ok(meta) = std::fs::metadata(&path) else {
        return FolderColors::new();
    };
    if meta.len() > MAX_FILE_BYTES {
        return FolderColors::new();
    }
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<FolderColors>(&bytes).ok())
        .map(|map| cleaned(&map))
        .unwrap_or_default()
}

/// Saves the colours (nothing is created while there are none).
pub fn save(root: &Path, colors: &FolderColors) -> Result<()> {
    let path = file_path(root);
    if colors.is_empty() && !path.exists() {
        return Ok(());
    }
    let json = serde_json::to_vec_pretty(colors).expect("colours serialize");
    atomic_write(&path, &json)?;
    Ok(())
}

/// The colours after folder `old` (and its subfolders) moved to `new`, or was
/// deleted (`new` = `None`).
pub fn moved(colors: &FolderColors, old: &str, new: Option<&str>) -> FolderColors {
    let prefix = format!("{old}/");
    colors
        .iter()
        .filter_map(|(path, color)| {
            let rest = if path == old {
                Some("")
            } else {
                path.strip_prefix(&prefix)
            };
            match (rest, new) {
                (None, _) => Some((path.clone(), color.clone())),
                (Some(_), None) => None,
                (Some(""), Some(new)) => Some((new.to_string(), color.clone())),
                (Some(rest), Some(new)) => Some((format!("{new}/{rest}"), color.clone())),
            }
        })
        .collect()
}

/// Three-way merge, folder by folder: a colour changed (or removed) on one side
/// only wins; changed on both sides, the other device's (`remote`) wins. Before
/// the first sync (`base` = `None`) both sides' colours are kept.
pub fn merge(
    local: &FolderColors,
    remote: &FolderColors,
    base: Option<&FolderColors>,
) -> FolderColors {
    let empty = FolderColors::new();
    let base = base.unwrap_or(&empty);
    let mut out = FolderColors::new();
    for path in local.keys().chain(remote.keys()).chain(base.keys()) {
        if out.contains_key(path) {
            continue;
        }
        let (l, r, b) = (local.get(path), remote.get(path), base.get(path));
        let pick = if l == r || r == b {
            l
        } else if l == b {
            r
        } else {
            // Both changed it: the other device's choice, unless it removed the
            // colour this device just picked.
            r.or(l)
        };
        if let Some(color) = pick {
            out.insert(path.clone(), color.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(items: &[(&str, &str)]) -> FolderColors {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn only_folder_paths_and_hex_colours_are_kept() {
        let raw = map(&[
            ("Work", "#E5484D"),
            ("Home", "red"),
            ("../Up", "#000000"),
            ("Work/../x", "#000000"),
            (".trash", "#000000"),
            ("Ok/Sub", "#0090ff"),
            ("Bad", "#0090ff;background:url(x)"),
            ("", "#000000"),
        ]);
        assert_eq!(
            cleaned(&raw),
            map(&[("Ok/Sub", "#0090ff"), ("Work", "#e5484d")])
        );
    }

    #[test]
    fn saved_and_loaded_with_the_notes() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &FolderColors::new()).unwrap();
        assert!(
            !file_path(dir.path()).exists(),
            "nothing written for no colours"
        );
        let colors = map(&[("Work", "#e5484d")]);
        save(dir.path(), &colors).unwrap();
        assert_eq!(load(dir.path()), colors);
        std::fs::write(file_path(dir.path()), "not json").unwrap();
        assert!(load(dir.path()).is_empty());
    }

    #[test]
    fn colours_follow_a_moved_folder_and_go_with_a_deleted_one() {
        let colors = map(&[
            ("Work", "#111111"),
            ("Work/Meetings", "#222222"),
            ("Workshop", "#333333"),
        ]);
        assert_eq!(
            moved(&colors, "Work", Some("Job")),
            map(&[
                ("Job", "#111111"),
                ("Job/Meetings", "#222222"),
                ("Workshop", "#333333")
            ])
        );
        assert_eq!(
            moved(&colors, "Work", None),
            map(&[("Workshop", "#333333")])
        );
    }

    #[test]
    fn three_way_merge() {
        let base = map(&[("A", "#aaaaaa"), ("B", "#bbbbbb"), ("C", "#cccccc")]);
        // Here: A changed, B removed, D added. There: C changed, E added.
        let local = map(&[("A", "#111111"), ("C", "#cccccc"), ("D", "#dddddd")]);
        let remote = map(&[
            ("A", "#aaaaaa"),
            ("B", "#bbbbbb"),
            ("C", "#333333"),
            ("E", "#eeeeee"),
        ]);
        assert_eq!(
            merge(&local, &remote, Some(&base)),
            map(&[
                ("A", "#111111"),
                ("C", "#333333"),
                ("D", "#dddddd"),
                ("E", "#eeeeee")
            ])
        );
        // Both changed A: the other device's colour wins.
        let local = map(&[("A", "#111111")]);
        let remote = map(&[("A", "#222222")]);
        assert_eq!(
            merge(&local, &remote, Some(&map(&[("A", "#aaaaaa")]))),
            remote
        );
        // First sync: both sides' colours are kept (the other device's on a clash).
        let local = map(&[("A", "#111111"), ("B", "#bbbbbb")]);
        let remote = map(&[("A", "#222222"), ("C", "#cccccc")]);
        assert_eq!(
            merge(&local, &remote, None),
            map(&[("A", "#222222"), ("B", "#bbbbbb"), ("C", "#cccccc")])
        );
    }
}
