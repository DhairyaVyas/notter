//! Folders whose notes aren't listed in All Notes (0.6.2). Kept with the notes
//! (`<notes folder>/.notter/hidden-folders.json`) and synced like folder
//! colours (see `folder_colors`), so a folder hidden on one device is hidden on
//! all of them.
//!
//! ```json
//! ["Archive", "Work/Old"]
//! ```
//!
//! A hidden folder's subfolders are hidden with it. The notes are still in their
//! folder, in search and everywhere else; only the All Notes list leaves them out.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::Result;
use crate::folder_colors::{self, DIR, MAX_ENTRIES, clean_path};

/// Folder paths ("Work/Old").
pub type HiddenFolders = BTreeSet<String>;

/// As the sync index carries them: `true` = hidden, `null` = shown again on some
/// device. A folder that isn't listed is unknown (see `folder_colors::SyncedColors`).
pub type SyncedHidden = BTreeMap<String, Option<bool>>;

const FILE: &str = "hidden-folders.json";

pub fn file_path(root: &Path) -> PathBuf {
    root.join(DIR).join(FILE)
}

/// Only folder paths as Notter writes them, at most `MAX_ENTRIES`.
pub fn cleaned<'a>(paths: impl IntoIterator<Item = &'a String>) -> HiddenFolders {
    paths
        .into_iter()
        .filter_map(|p| clean_path(p))
        .take(MAX_ENTRIES)
        .collect()
}

/// The hidden folders of this notes folder (none if the file is missing or
/// can't be read).
pub fn load(root: &Path) -> HiddenFolders {
    folder_colors::read_small(root, &file_path(root))
        .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
        .map(|list| cleaned(&list))
        .unwrap_or_default()
}

/// Saves the list (nothing is created while there are none). Only valid
/// paths, at most `MAX_ENTRIES`, so the file always loads again.
pub fn save(root: &Path, hidden: &HiddenFolders) -> Result<()> {
    let path = file_path(root);
    if hidden.is_empty() && !path.exists() {
        return Ok(());
    }
    let json = serde_json::to_vec_pretty(&cleaned(hidden)).expect("folder list serializes");
    folder_colors::write_small(root, &path, &json)
}

/// Whether a note in `folder` is hidden: the folder or one above it is.
pub fn hides(hidden: &HiddenFolders, folder: &str) -> bool {
    let mut f = folder;
    while !f.is_empty() {
        if hidden.contains(f) {
            return true;
        }
        f = f.rfind('/').map_or("", |cut| &f[..cut]);
    }
    false
}

fn as_map(hidden: &HiddenFolders) -> BTreeMap<String, bool> {
    hidden.iter().map(|p| (p.clone(), true)).collect()
}

/// The list after folder `old` (and its subfolders) moved to `new`, or was
/// deleted (`new` = `None`).
pub fn moved(hidden: &HiddenFolders, old: &str, new: Option<&str>) -> HiddenFolders {
    folder_colors::moved(&as_map(hidden), old, new)
        .into_keys()
        .collect()
}

/// Only valid entries of a synced list (`false` counts as shown again).
pub fn cleaned_synced(map: &SyncedHidden) -> SyncedHidden {
    map.iter()
        .filter_map(|(path, hidden)| Some((clean_path(path)?, hidden.filter(|h| *h))))
        .take(2 * MAX_ENTRIES)
        .collect()
}

/// Three-way merge, folder by folder, as for colours (`folder_colors::merge`).
/// Returns this device's list and the list for the sync index.
pub fn merge(
    local: &HiddenFolders,
    remote: &SyncedHidden,
    base: Option<&HiddenFolders>,
) -> (HiddenFolders, SyncedHidden) {
    let base = base.map(as_map);
    let (mine, synced) = folder_colors::merge(&as_map(local), remote, base.as_ref());
    (mine.into_keys().collect(), synced)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> HiddenFolders {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn saved_loaded_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &HiddenFolders::new()).unwrap();
        assert!(!file_path(dir.path()).exists(), "nothing written for none");
        save(dir.path(), &set(&["Archive", "Work/Old"])).unwrap();
        assert_eq!(load(dir.path()), set(&["Archive", "Work/Old"]));
        std::fs::write(
            file_path(dir.path()),
            r#"["Ok", "../Up", "", ".trash", "A/../B"]"#,
        )
        .unwrap();
        assert_eq!(load(dir.path()), set(&["Ok"]));
        std::fs::write(file_path(dir.path()), "not json").unwrap();
        assert!(load(dir.path()).is_empty());
    }

    #[test]
    fn a_full_list_saves_as_a_file_that_loads() {
        let dir = tempfile::tempdir().unwrap();
        let list: HiddenFolders = (0..MAX_ENTRIES + 50)
            .map(|i| {
                // Folder names are at most 80 characters: several of them.
                let mut p = format!("{i:05}");
                while p.len() < folder_colors::MAX_PATH_BYTES - 2 {
                    let room = (folder_colors::MAX_PATH_BYTES - p.len() - 1) / 2;
                    p.push('/');
                    p.push_str(&"ü".repeat(room.min(40)));
                }
                p
            })
            .collect();
        save(dir.path(), &list).unwrap();
        let len = std::fs::metadata(file_path(dir.path())).unwrap().len();
        assert!(len <= folder_colors::MAX_FILE_BYTES, "{len}");
        assert_eq!(load(dir.path()).len(), MAX_ENTRIES);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_read_or_written_through() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        std::fs::create_dir_all(root.join(DIR)).unwrap();
        symlink("/dev/zero", file_path(&root)).unwrap();
        assert!(load(&root).is_empty());
        std::fs::remove_dir_all(root.join(DIR)).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        symlink(&elsewhere, root.join(DIR)).unwrap();
        assert!(save(&root, &set(&["Archive"])).is_err());
        assert!(!elsewhere.join(FILE).exists());
    }

    #[test]
    fn subfolders_are_hidden_with_their_folder() {
        let hidden = set(&["Archive"]);
        assert!(hides(&hidden, "Archive"));
        assert!(hides(&hidden, "Archive/2024/May"));
        assert!(!hides(&hidden, "Archived"));
        assert!(!hides(&hidden, ""));
        assert!(!hides(&hidden, "Work"));
    }

    #[test]
    fn follows_moves_and_deletes() {
        let hidden = set(&["Archive", "Archive/Old", "Archived"]);
        assert_eq!(
            moved(&hidden, "Archive", Some("Work/Archive")),
            set(&["Archived", "Work/Archive", "Work/Archive/Old"])
        );
        assert_eq!(moved(&hidden, "Archive", None), set(&["Archived"]));
    }

    #[test]
    fn merged_like_colours() {
        let base = set(&["A", "B"]);
        // Here: B shown again, C hidden. There: A shown again, D hidden.
        let local = set(&["A", "C"]);
        let remote: SyncedHidden = [
            ("A".to_string(), None),
            ("B".to_string(), Some(true)),
            ("D".to_string(), Some(true)),
            ("../E".to_string(), Some(true)),
            ("F".to_string(), Some(false)),
        ]
        .into_iter()
        .collect();
        let remote = cleaned_synced(&remote);
        let (mine, list) = merge(&local, &remote, Some(&base));
        assert_eq!(mine, set(&["C", "D"]));
        assert_eq!(list.get("A"), Some(&None));
        assert_eq!(list.get("B"), Some(&None));
        assert_eq!(list.get("C"), Some(&Some(true)));
        assert_eq!(list.get("F"), Some(&None));
        assert!(!list.contains_key("../E"));
        // First sync: both sides' folders stay hidden.
        let (mine, _) = merge(
            &set(&["A"]),
            &cleaned_synced(&[("B".to_string(), Some(true))].into_iter().collect()),
            None,
        );
        assert_eq!(mine, set(&["A", "B"]));
    }
}
