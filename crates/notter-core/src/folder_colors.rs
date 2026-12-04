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

use crate::library::{atomic_write, clean_folder};
use crate::{Error, Result};

/// Folder path -> colour (`#rrggbb`).
pub type FolderColors = BTreeMap<String, String>;

pub(crate) const DIR: &str = ".notter";
const FILE: &str = "folder-colors.json";
/// More folders than anyone colours by hand; keeps a strange file small.
/// With paths of at most [`MAX_PATH_BYTES`], a full list stays well under
/// [`MAX_FILE_BYTES`], so a file Notter saves is always one it loads.
pub(crate) const MAX_ENTRIES: usize = 2_000;
pub(crate) const MAX_PATH_BYTES: usize = 400;
pub(crate) const MAX_FILE_BYTES: u64 = 1024 * 1024;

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
    (!clean.is_empty() && clean == path && path.len() <= MAX_PATH_BYTES).then_some(clean)
}

/// `.notter` in the notes folder is a link (to somewhere else): its files are
/// neither read nor written through it.
fn dir_is_link(root: &Path) -> bool {
    std::fs::symlink_metadata(root.join(DIR)).is_ok_and(|m| m.file_type().is_symlink())
}

/// Reads one of the small files in `.notter`: only a regular file (not a link,
/// which could lead to `/dev/zero` or a pipe and hang or fill the memory), and
/// at most [`MAX_FILE_BYTES`]. `None` if it is missing or not acceptable.
pub(crate) fn read_small(root: &Path, path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    if dir_is_link(root) {
        return None;
    }
    let (file, meta) = crate::library::open_regular(path).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FILE_BYTES).then_some(bytes)
}

/// Writes one of the small files in `.notter` (`json` already serialized).
pub(crate) fn write_small(root: &Path, path: &Path, json: &[u8]) -> Result<()> {
    if dir_is_link(root) {
        return Err(Error::Invalid(
            "Folder settings can't be saved: the hidden “.notter” folder in the notes folder is a link to somewhere else. Delete that link and try again."
                .into(),
        ));
    }
    // Can't happen within the caps above; never write a file `load` would refuse.
    if json.len() as u64 > MAX_FILE_BYTES {
        return Err(Error::Invalid("Too many folder settings to save.".into()));
    }
    atomic_write(path, json)?;
    Ok(())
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
    read_small(root, &file_path(root))
        .and_then(|bytes| serde_json::from_slice::<FolderColors>(&bytes).ok())
        .map(|map| cleaned(&map))
        .unwrap_or_default()
}

/// Saves the colours (nothing is created while there are none). Only valid
/// entries, at most [`MAX_ENTRIES`], so the file always loads again.
pub fn save(root: &Path, colors: &FolderColors) -> Result<()> {
    let path = file_path(root);
    if colors.is_empty() && !path.exists() {
        return Ok(());
    }
    let json = serde_json::to_vec_pretty(&cleaned(colors)).expect("colours serialize");
    write_small(root, &path, &json)
}

/// The colours (or any per-folder setting) after folder `old` (and its
/// subfolders) moved to `new`, or was deleted (`new` = `None`).
pub fn moved<V: Clone>(
    colors: &BTreeMap<String, V>,
    old: &str,
    new: Option<&str>,
) -> BTreeMap<String, V> {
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

/// Colours as the sync index carries them. `null` marks a colour removed on some
/// device. A folder that isn't listed is *unknown*, never "removed": an older
/// version (0.6.0) rewrites the index without colours, and a device that hasn't
/// seen them since only lists its own.
pub type SyncedColors = BTreeMap<String, Option<String>>;

/// Only valid entries of a synced list (a bad colour counts as unknown).
pub fn cleaned_synced(map: &SyncedColors) -> SyncedColors {
    map.iter()
        .filter_map(|(path, color)| {
            let path = clean_path(path)?;
            match color {
                None => Some((path, None)),
                Some(c) => Some((path, Some(clean_color(c)?))),
            }
        })
        .take(2 * MAX_ENTRIES)
        .collect()
}

/// Three-way merge, folder by folder: a colour changed (or removed) on one side
/// only wins; changed on both sides, the other device's (`remote`) wins. A folder
/// the remote list doesn't mention counts as unchanged there. Before the first
/// sync (`base` = `None`) both sides' colours are kept.
///
/// Returns this device's colours and the list for the sync index. Also used for
/// other per-folder settings synced the same way (`crate::hidden_folders`).
#[allow(clippy::type_complexity)]
pub fn merge<V: Clone + PartialEq>(
    local: &BTreeMap<String, V>,
    remote: &BTreeMap<String, Option<V>>,
    base: Option<&BTreeMap<String, V>>,
) -> (BTreeMap<String, V>, BTreeMap<String, Option<V>>) {
    let empty = BTreeMap::new();
    let base = base.unwrap_or(&empty);
    let paths: std::collections::BTreeSet<&String> = local
        .keys()
        .chain(remote.keys())
        .chain(base.keys())
        .collect();
    let mut mine = BTreeMap::new();
    let mut synced = BTreeMap::new();
    for path in paths {
        let (l, b) = (local.get(path), base.get(path));
        let r = match remote.get(path) {
            Some(r) => r.as_ref(),
            None => b,
        };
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
            mine.insert(path.clone(), color.clone());
        }
        synced.insert(path.clone(), pick.cloned());
    }
    (mine, synced)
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

    /// The most colours with the longest paths still make a file `load` takes
    /// (before, a full list was about 5 MB and loaded as no colours at all).
    #[test]
    fn a_full_list_saves_as_a_file_that_loads() {
        let dir = tempfile::tempdir().unwrap();
        // Multi-byte characters: the longest paths in bytes.
        let colors: FolderColors = (0..MAX_ENTRIES + 50)
            .map(|i| {
                // Folder names are at most 80 characters: several of them.
                let mut p = format!("{i:05}");
                while p.len() < MAX_PATH_BYTES - 2 {
                    let room = (MAX_PATH_BYTES - p.len() - 1) / 2;
                    p.push('/');
                    p.push_str(&"ü".repeat(room.min(40)));
                }
                (p, "#abcdef".to_string())
            })
            .collect();
        save(dir.path(), &colors).unwrap();
        let len = std::fs::metadata(file_path(dir.path())).unwrap().len();
        assert!(len <= MAX_FILE_BYTES, "{len}");
        let back = load(dir.path());
        assert_eq!(back.len(), MAX_ENTRIES);
        assert_eq!(back, cleaned(&colors));
    }

    #[cfg(unix)]
    #[test]
    fn links_and_pipes_are_not_read_or_written_through() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        std::fs::create_dir_all(root.join(DIR)).unwrap();
        // A link to an endless file, and a pipe that never answers: no colours,
        // and no hang.
        symlink("/dev/zero", file_path(&root)).unwrap();
        assert!(load(&root).is_empty());
        std::fs::remove_file(file_path(&root)).unwrap();
        let fifo = std::process::Command::new("mkfifo")
            .arg(file_path(&root))
            .status();
        if fifo.is_ok_and(|s| s.success()) {
            assert!(load(&root).is_empty());
            std::fs::remove_file(file_path(&root)).unwrap();
        }
        // `.notter` itself a link to another folder: not used either way.
        std::fs::remove_dir(root.join(DIR)).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join(FILE), r##"{"Work": "#111111"}"##).unwrap();
        symlink(&elsewhere, root.join(DIR)).unwrap();
        assert!(load(&root).is_empty());
        let err = save(&root, &map(&[("Home", "#222222")])).unwrap_err();
        assert!(err.to_string().contains("link"), "{err}");
        assert_eq!(
            std::fs::read_to_string(elsewhere.join(FILE)).unwrap(),
            r##"{"Work": "#111111"}"##
        );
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

    fn synced(items: &[(&str, Option<&str>)]) -> SyncedColors {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.map(str::to_string)))
            .collect()
    }

    fn all_set(colors: &FolderColors) -> SyncedColors {
        colors
            .iter()
            .map(|(k, v)| (k.clone(), Some(v.clone())))
            .collect()
    }

    #[test]
    fn three_way_merge() {
        let base = map(&[("A", "#aaaaaa"), ("B", "#bbbbbb"), ("C", "#cccccc")]);
        // Here: A changed, B removed, D added. There: C changed, E added.
        let local = map(&[("A", "#111111"), ("C", "#cccccc"), ("D", "#dddddd")]);
        let remote = synced(&[
            ("A", Some("#aaaaaa")),
            ("B", Some("#bbbbbb")),
            ("C", Some("#333333")),
            ("E", Some("#eeeeee")),
        ]);
        let (mine, list) = merge(&local, &remote, Some(&base));
        assert_eq!(
            mine,
            map(&[
                ("A", "#111111"),
                ("C", "#333333"),
                ("D", "#dddddd"),
                ("E", "#eeeeee")
            ])
        );
        let mut expected = all_set(&mine);
        expected.insert("B".into(), None);
        assert_eq!(list, expected, "B is marked removed");

        // Both changed A: the other device's colour wins.
        let (mine, _) = merge(
            &map(&[("A", "#111111")]),
            &synced(&[("A", Some("#222222"))]),
            Some(&map(&[("A", "#aaaaaa")])),
        );
        assert_eq!(mine, map(&[("A", "#222222")]));

        // First sync: both sides' colours are kept (the other device's on a clash).
        let local = map(&[("A", "#111111"), ("B", "#bbbbbb")]);
        let remote = synced(&[("A", Some("#222222")), ("C", Some("#cccccc"))]);
        assert_eq!(
            merge(&local, &remote, None).0,
            map(&[("A", "#222222"), ("B", "#bbbbbb"), ("C", "#cccccc")])
        );
    }

    #[test]
    fn removed_elsewhere_goes_but_unlisted_stays() {
        let base = map(&[("A", "#aaaaaa"), ("B", "#bbbbbb")]);
        // A removed on another device; B not listed at all (an older version
        // rewrote the list, or a device that only knows its own colours).
        let remote = synced(&[("A", None), ("C", Some("#cccccc"))]);
        let (mine, list) = merge(&base, &remote, Some(&base));
        assert_eq!(mine, map(&[("B", "#bbbbbb"), ("C", "#cccccc")]));
        assert_eq!(
            list,
            synced(&[("A", None), ("B", Some("#bbbbbb")), ("C", Some("#cccccc"))])
        );
        // No list at all changes nothing here.
        assert_eq!(merge(&base, &SyncedColors::new(), Some(&base)).0, base);
    }

    #[test]
    fn synced_lists_are_checked() {
        let raw = synced(&[
            ("A", Some("#AAAAAA")),
            ("B", None),
            ("C", Some("url(x)")),
            ("../D", None),
        ]);
        assert_eq!(
            cleaned_synced(&raw),
            synced(&[("A", Some("#aaaaaa")), ("B", None)])
        );
    }
}
