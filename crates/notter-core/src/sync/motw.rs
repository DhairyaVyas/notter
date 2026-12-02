//! "Mark of the Web" for files sync downloads into `_attachments/` (Windows).
//!
//! Windows remembers that a file came from the internet in a small hidden
//! part of the file (an NTFS alternate data stream named `Zone.Identifier`).
//! Office then opens such documents in Protected View, and Windows warns
//! before running them, just as for a file downloaded with a browser.
//! Elsewhere this does nothing. It never fails a sync: a drive without such
//! streams (FAT32, some network drives) simply gets no mark.

use std::path::Path;

/// The text of the `Zone.Identifier` stream: zone 3 is "Internet".
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn zone_identifier() -> &'static str {
    "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=about:internet\r\n"
}

/// Marks `path` as downloaded from the internet (Windows only, best effort).
pub(crate) fn mark_from_internet(path: &Path) {
    #[cfg(windows)]
    {
        // (Writing the stream of a missing file would create an empty file.)
        if path.is_file() {
            let mut stream = path.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            let _ = std::fs::write(std::path::PathBuf::from(stream), zone_identifier());
        }
    }
    #[cfg(not(windows))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_identifier_says_internet() {
        let z = zone_identifier();
        assert!(z.starts_with("[ZoneTransfer]\r\n"));
        assert!(z.contains("\r\nZoneId=3\r\n"));
        // Windows' own files use CRLF line ends throughout.
        assert!(!z.replace("\r\n", "").contains('\n'));
        assert!(z.ends_with("\r\n"));
    }

    #[test]
    fn marking_never_fails_or_changes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("photo.png");
        std::fs::write(&f, b"PNG").unwrap();
        mark_from_internet(&f);
        assert_eq!(std::fs::read(&f).unwrap(), b"PNG");
        // A missing file is fine too, and isn't created.
        mark_from_internet(&dir.path().join("missing.png"));
        assert!(!dir.path().join("missing.png").exists());
        // No stray "photo.png:Zone.Identifier" file next to it.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
