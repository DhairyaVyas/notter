//! "Export everything as .zip" and "Import a folder of .md files".

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::library::{Library, clean_folder};
use crate::names::{is_reserved_dir_name, safe_name, unique_file_name};
use crate::{ATTACHMENTS_DIR, Error, Result, TRASH_DIR};

const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif", "heic",
];

fn ext_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// What went into a zip file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipSummary {
    /// Notes (`.md` files outside `_attachments`).
    pub notes: usize,
    /// All files: notes, attachments and anything else in the folders.
    pub files: usize,
    /// Size of the finished zip file in bytes.
    pub bytes: u64,
}

/// Zips the notes folder (notes, folders and attachments; not Recently Deleted
/// or hidden files). Returns the number of notes written.
pub fn export_zip(root: &Path, dest: &Path) -> Result<usize> {
    Ok(write_zip(root, None, dest, |_, _| {})?.notes)
}

/// Automatic backups (Settings → Backup): one zip a day, the newest
/// [`KEEP_BACKUPS`] kept, named so they sort by date. Their own name, so a
/// "Notter backup …" made by hand (Back Up All Notes) is never deleted.
pub const BACKUP_PREFIX: &str = "Notter daily backup ";
pub const KEEP_BACKUPS: usize = 10;

/// "Notter daily backup 2026-12-09.zip".
pub fn backup_file_name(day: chrono::NaiveDate) -> String {
    format!("{BACKUP_PREFIX}{}.zip", day.format("%Y-%m-%d"))
}

/// Whether `name` is one of the automatic backups (others in the folder are never touched).
pub fn is_backup_file(name: &str) -> bool {
    name.strip_prefix(BACKUP_PREFIX)
        .and_then(|rest| rest.strip_suffix(".zip"))
        .is_some_and(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok())
}

/// The automatic backups among `names` to delete so that the newest `keep` stay.
pub fn backups_to_delete(names: &[String], keep: usize) -> Vec<String> {
    let mut backups: Vec<&String> = names.iter().filter(|n| is_backup_file(n)).collect();
    backups.sort_by(|a, b| b.cmp(a));
    backups.into_iter().skip(keep).cloned().collect()
}

/// Today's automatic backup: a zip of every note in `dir` (made again if
/// there's one from today already), then the oldest beyond [`KEEP_BACKUPS`]
/// deleted. Returns the zip's path and what's in it.
pub fn daily_backup(
    root: &Path,
    dir: &Path,
    day: chrono::NaiveDate,
) -> Result<(PathBuf, ZipSummary)> {
    if !dir.is_dir() {
        return Err(Error::Invalid(format!(
            "The backup folder isn't there: {}",
            dir.display()
        )));
    }
    let dest = dir.join(backup_file_name(day));
    let summary = write_zip(root, None, &dest, |_, _| {})?;
    let names: Vec<String> = fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    for old in backups_to_delete(&names, KEEP_BACKUPS) {
        let _ = fs::remove_file(dir.join(old));
    }
    Ok((dest, summary))
}

/// Names that never go into a zip: hidden files and folders (Recently Deleted,
/// the app's temp files, `.git`, `.DS_Store`, …) and other programs' temp and
/// lock files (`~$Report.docx`, `notes.md~`, `x.tmp`, `Thumbs.db`, …).
fn skipped(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.')
        || name.starts_with("~$")
        || name.ends_with('~')
        || [".tmp", ".partial", ".crdownload"]
            .iter()
            .any(|ext| lower.ends_with(ext))
        || lower == "thumbs.db"
        || lower == "desktop.ini"
}

/// Files that are compressed already: stored as they are (faster, same size).
fn compressed_already(name: &str) -> bool {
    const EXTS: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "zip", "gz", "7z", "rar", "mp3",
        "m4a", "aac", "ogg", "mp4", "mov", "m4v", "webm", "docx", "xlsx", "pptx", "odt", "ods",
        "epub",
    ];
    EXTS.contains(&ext_of(name).as_str())
}

/// One file or folder to put in the zip.
struct ZipEntry {
    /// Name in the zip ("/"-separated; folders end with "/").
    name: String,
    /// The file on disk (`None` for folders).
    source: Option<PathBuf>,
    /// Links to `_attachments` in this note need rewriting: (folder depth on
    /// disk, folder depth in the zip).
    relink: Option<(usize, usize)>,
    /// Folders: when they were last changed (files: read when they're written).
    time: Option<zip::DateTime>,
}

fn folder_entry(name: String, dir: &Path) -> ZipEntry {
    ZipEntry {
        name,
        source: None,
        relink: None,
        time: fs::metadata(dir).ok().as_ref().and_then(zip_time),
    }
}

fn file_entry(name: String, path: PathBuf) -> ZipEntry {
    ZipEntry {
        name,
        source: Some(path),
        relink: None,
        time: None,
    }
}

/// "/"-separated path of `path` relative to `base`.
fn rel_name(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// A folder path from the app ("Work/Projects"), checked to be a real folder
/// inside the notes folder: no `..`, hidden or Windows drive parts ("C:"
/// would be the drive's current folder), and not a link to a folder elsewhere.
fn checked_folder(root: &Path, folder: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|p| p.starts_with('.') || p.contains(['\\', ':', '\0']))
    {
        return Err(Error::Invalid("That isn't a folder in your notes.".into()));
    }
    let dir = parts.iter().fold(root.to_path_buf(), |d, p| d.join(p));
    if !dir.is_dir() {
        return Err(Error::NotFound(format!("Folder \"{folder}\"")));
    }
    let inside = match (dir.canonicalize(), root.canonicalize()) {
        (Ok(d), Ok(r)) => d.starts_with(&r) && d != r,
        _ => false,
    };
    if !inside {
        return Err(Error::Invalid("That isn't a folder in your notes.".into()));
    }
    Ok(dir)
}

/// Adds every file and folder under `base` (the notes folder, or one folder
/// in it) to `out`, named relative to `name_base`.
fn plan_entries(base: &Path, name_base: &Path, out: &mut Vec<ZipEntry>) -> Result<()> {
    let walker = walkdir::WalkDir::new(base)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !skipped(&e.file_name().to_string_lossy()));
    for entry in walker {
        let entry = entry.map_err(|e| Error::Other(e.to_string()))?;
        if entry.depth() == 0 && base == name_base {
            continue;
        }
        let name = rel_name(name_base, entry.path());
        if entry.file_type().is_dir() {
            out.push(folder_entry(format!("{name}/"), entry.path()));
        } else if entry.file_type().is_file() {
            out.push(file_entry(name, entry.path().to_path_buf()));
        }
    }
    Ok(())
}

/// For a folder's zip: adds the `_attachments` files its notes link to, and
/// marks the notes whose links need fewer "../" because they sit higher up in
/// the zip than on disk ("Work/Projects/Plan.md" is "Projects/Plan.md").
fn add_linked_attachments(root: &Path, lift: usize, entries: &mut Vec<ZipEntry>) {
    let prefix = format!("{ATTACHMENTS_DIR}/");
    let mut linked = std::collections::BTreeSet::new();
    for e in entries.iter_mut() {
        let Some(src) = &e.source else { continue };
        if ext_of(&e.name) != "md" {
            continue;
        }
        let in_zip = e.name.matches('/').count();
        if lift > 0 {
            e.relink = Some((in_zip + lift, in_zip));
        }
        let Ok(body) = crate::library::read_note_text(src) else {
            continue;
        };
        let note_dir = rel_name(root, src.parent().unwrap_or(root));
        for dest in crate::csvtext::link_destinations(&body) {
            if let Some(target) = crate::csvtext::resolve(&note_dir, &dest)
                && let Some(name) = target.strip_prefix(&prefix)
                && !name.split('/').any(skipped)
            {
                linked.insert(target);
            }
        }
    }
    // Only files really inside the notes folder: a link in `_attachments`
    // could otherwise pull any file on the computer into the zip.
    let Ok(real_root) = root.canonicalize() else {
        return;
    };
    let files: Vec<ZipEntry> = linked
        .into_iter()
        .filter_map(|target| {
            let path = target.split('/').fold(root.to_path_buf(), |d, p| d.join(p));
            let real = path.canonicalize().ok()?;
            (real.starts_with(&real_root) && real.is_file()).then(|| file_entry(target, real))
        })
        .collect();
    if !files.is_empty() {
        entries.push(folder_entry(prefix, &root.join(ATTACHMENTS_DIR)));
        entries.extend(files);
    }
}

/// Writes a .zip of the whole notes folder (`folder` = None) or of one folder
/// in it ("Work/Projects"). A folder's zip holds that folder with its
/// subfolders ("Projects/…") plus the files in `_attachments` its notes link
/// to, with the links adjusted so they still work inside the zip.
///
/// Files are streamed into the zip one at a time (never all in memory), and
/// the zip is written next to `dest` and renamed when complete, so a failed
/// backup never leaves a half-written file behind. `progress(done, total)` is
/// called before the first file and after each one.
pub fn write_zip(
    root: &Path,
    folder: Option<&str>,
    dest: &Path,
    mut progress: impl FnMut(usize, usize),
) -> Result<ZipSummary> {
    let real_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let dest_dir = dest
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .unwrap_or_default();
    if dest.starts_with(root) || dest_dir.starts_with(&real_root) {
        return Err(Error::Invalid(
            "Choose a place outside the notes folder for the export.".into(),
        ));
    }

    let mut entries = Vec::new();
    match folder
        .map(|f| f.trim_matches('/'))
        .filter(|f| !f.is_empty())
    {
        None => plan_entries(root, root, &mut entries)?,
        Some(folder) => {
            let dir = checked_folder(root, folder)?;
            plan_entries(&dir, dir.parent().unwrap_or(root), &mut entries)?;
            let lift = folder.split('/').filter(|p| !p.is_empty()).count() - 1;
            add_linked_attachments(root, lift, &mut entries);
        }
    }

    let total = entries.iter().filter(|e| e.source.is_some()).count();
    progress(0, total);
    let tmp = dest.with_extension("zip.partial");
    let result = write_entries(&entries, &tmp, total, &mut progress).and_then(|notes| {
        fs::rename(&tmp, dest)?;
        Ok(ZipSummary {
            notes,
            files: total,
            bytes: fs::metadata(dest)?.len(),
        })
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// A file's modification time as a zip timestamp (local time, as other zip
/// programs write it). `None` before 1980, which zip files can't store.
fn zip_time(meta: &fs::Metadata) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let t: chrono::DateTime<chrono::Local> = meta.modified().ok()?.into();
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).ok()?,
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .ok()
}

/// Writes the entries into a new zip file at `path`. Returns the number of notes.
fn write_entries(
    entries: &[ZipEntry],
    path: &Path,
    total: usize,
    progress: &mut impl FnMut(usize, usize),
) -> Result<usize> {
    let zerr = |e: zip::result::ZipError| Error::Other(e.to_string());
    let attachments = format!("{ATTACHMENTS_DIR}/");
    let file = fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::with_capacity(256 * 1024, file));
    let base = zip::write::SimpleFileOptions::default();
    let (mut notes, mut done) = (0, 0);
    for e in entries {
        let Some(src) = &e.source else {
            let mut opts = base.unix_permissions(0o755);
            if let Some(t) = e.time {
                opts = opts.last_modified_time(t);
            }
            zip.add_directory(e.name.as_str(), opts).map_err(zerr)?;
            continue;
        };
        let mut f = fs::File::open(src)?;
        let meta = f.metadata()?;
        let method = if compressed_already(&e.name) {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        let mut opts = base
            .compression_method(method)
            .unix_permissions(0o644)
            .large_file(meta.len() >= u64::from(u32::MAX));
        if let Some(t) = zip_time(&meta) {
            opts = opts.last_modified_time(t);
        }
        zip.start_file(e.name.as_str(), opts).map_err(zerr)?;
        let mut text = String::new();
        match e.relink {
            Some((from, to)) if f.read_to_string(&mut text).is_ok() => {
                let text = crate::library::rewrite_attachment_links(&text, from, to);
                zip.write_all(text.as_bytes())?;
            }
            Some(_) => {
                // Not text after all: copy it as it is.
                f.seek(SeekFrom::Start(0))?;
                io::copy(&mut f, &mut zip)?;
            }
            None => {
                io::copy(&mut f, &mut zip)?;
            }
        }
        if ext_of(&e.name) == "md" && !e.name.starts_with(&attachments) {
            notes += 1;
        }
        done += 1;
        progress(done, total);
    }
    let mut out = zip.finish().map_err(zerr)?;
    out.flush()?;
    out.get_ref().sync_all()?;
    Ok(notes)
}

/// Copies every .md file (and images next to them) from `src` into the notes
/// folder, keeping the subfolder structure, then indexes them.
/// Returns the number of notes imported.
pub fn import_folder(lib: &mut Library, src: &Path) -> Result<usize> {
    let root = lib.root().to_path_buf();
    let src = src.canonicalize()?;
    if let Ok(r) = root.canonicalize()
        && (src.starts_with(&r) || r.starts_with(&src))
    {
        return Err(Error::Invalid(
            "That folder is (or contains) the notes folder itself.".into(),
        ));
    }
    let mut count = 0;
    let walker = walkdir::WalkDir::new(&src).into_iter().filter_entry(|e| {
        e.depth() == 0 || {
            let n = e.file_name().to_string_lossy();
            !n.starts_with('.') && !(e.file_type().is_dir() && n == "node_modules")
        }
    });
    for entry in walker.filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry.path().strip_prefix(&src).expect("inside src");
        let name = entry.file_name().to_string_lossy().into_owned();
        let ext = ext_of(&name);
        let is_note = ext == "md" || ext == "markdown";
        if !is_note && !IMAGE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let dir: Vec<String> = rel
            .parent()
            .map(|p| {
                p.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        // Keep the attachments folder name so image links keep working.
        let folder = dir
            .iter()
            .map(|d| {
                if d.eq_ignore_ascii_case(crate::ATTACHMENTS_DIR) {
                    d.clone()
                } else {
                    safe_name(d)
                }
            })
            .filter(|d| {
                d != TRASH_DIR
                    && (!is_reserved_dir_name(d) || d.eq_ignore_ascii_case(crate::ATTACHMENTS_DIR))
            })
            .collect::<Vec<_>>()
            .join("/");
        let folder = if folder
            .split('/')
            .any(|d| d.eq_ignore_ascii_case(crate::ATTACHMENTS_DIR))
        {
            folder
        } else {
            clean_folder(&folder)
        };
        let target_dir = lib.abs(&folder);
        fs::create_dir_all(&target_dir)?;
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
        let out_ext = if is_note {
            "md".to_string()
        } else {
            ext.clone()
        };
        let file = unique_file_name(&safe_name(stem), &out_ext, |n| target_dir.join(n).exists());
        fs::copy(entry.path(), target_dir.join(&file))?;
        if is_note {
            count += 1;
        }
    }
    lib.rescan()?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_then_import_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let mut a = Library::open_in_memory(tmp.path().join("a")).unwrap();
        let f = a.create_folder("", "Work").unwrap();
        a.create(&f, "# Plan\n\nhello").unwrap();
        let gone = a.create("", "# Gone\n").unwrap();
        a.trash(&gone.id).unwrap();
        let zip_path = tmp.path().join("out.zip");
        assert_eq!(export_zip(&tmp.path().join("a"), &zip_path).unwrap(), 1);
        assert!(export_zip(&tmp.path().join("a"), &tmp.path().join("a/x.zip")).is_err());

        // Unzip by hand into a plain folder, then import it into another library.
        let plain = tmp.path().join("plain");
        let mut archive = zip::ZipArchive::new(fs::File::open(&zip_path).unwrap()).unwrap();
        archive.extract(&plain).unwrap();
        fs::write(plain.join("loose.markdown"), "# Loose\n").unwrap();
        fs::write(plain.join("notes.txt"), "ignored").unwrap();

        let mut b = Library::open_in_memory(tmp.path().join("b")).unwrap();
        assert_eq!(import_folder(&mut b, &plain).unwrap(), 2);
        let titles: Vec<String> = b.list().into_iter().map(|m| m.title).collect();
        assert!(titles.contains(&"Plan".to_string()) && titles.contains(&"Loose".to_string()));
        assert!(b.folders().contains(&"Work".to_string()));
        // Importing the same folder again keeps both copies, with distinct ids.
        assert_eq!(import_folder(&mut b, &plain).unwrap(), 2);
        assert_eq!(b.len(), 4);
        assert!(import_folder(&mut b, &tmp.path().join("b")).is_err());
    }

    /// Every entry of a zip: name -> contents (None for folders).
    fn read_zip(path: &Path) -> std::collections::BTreeMap<String, Option<Vec<u8>>> {
        let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        let mut out = std::collections::BTreeMap::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            if f.is_dir() {
                out.insert(name, None);
            } else {
                let mut bytes = Vec::new();
                f.read_to_end(&mut bytes).unwrap();
                out.insert(name, Some(bytes));
            }
        }
        out
    }

    fn write(root: &Path, rel: &str, bytes: &[u8]) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// A notes folder with nested and unicode folders, attachments and the
    /// files a backup leaves out.
    fn sample_notes(root: &Path) -> Vec<u8> {
        // Bytes that don't compress, bigger than the copy buffer.
        let mut x = 0x2545_f491_u32;
        let big: Vec<u8> = (0..3_000_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        write(root, "Inbox.md", b"# Inbox\n\nhello\n");
        write(
            root,
            "Work/Projects/Plan.md",
            b"# Plan\n\n![chart](../../_attachments/chart.png)\n[spec](<../../_attachments/my spec.pdf>)\n",
        );
        write(
            root,
            "Work/Projects/Deep/Inner.md",
            b"# Inner\n\n[data](../../../_attachments/data%20set.csv)\n",
        );
        write(
            root,
            "Work/Other.md",
            b"# Other\n\n![x](../_attachments/other.png)\n",
        );
        write(
            root,
            "Café/Crème brûlée.md",
            "# Crème brûlée\n\n4 œufs\n".as_bytes(),
        );
        write(
            root,
            "日本語/メモ.md",
            "# メモ\n\n日本語のテキスト\n".as_bytes(),
        );
        write(root, "_attachments/chart.png", &big);
        write(root, "_attachments/my spec.pdf", b"%PDF-1.4 spec");
        write(root, "_attachments/data set.csv", b"a,b\n1,2\n");
        write(root, "_attachments/other.png", b"other");
        fs::create_dir_all(root.join("Empty")).unwrap();
        // Left out: Recently Deleted, hidden files, temp and lock files.
        write(root, ".trash/Gone.md", b"# Gone\n");
        write(root, ".git/config", b"[core]");
        write(root, "Work/.notter-01ABC.tmp", b"half-written");
        write(root, "Work/.DS_Store", b"x");
        write(root, "Work/~$Report.docx", b"lock");
        write(root, "Work/draft.md~", b"backup");
        write(root, "Work/download.crdownload", b"x");
        write(root, "Thumbs.db", b"x");
        big
    }

    #[test]
    fn backup_has_every_note_folder_and_attachment() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("notes");
        let big = sample_notes(&root);
        let dest = tmp.path().join("Notter backup 2026-11-29.zip");
        let mut calls = Vec::new();
        let summary =
            write_zip(&root, None, &dest, |done, total| calls.push((done, total))).unwrap();
        assert_eq!(summary.notes, 6);
        assert_eq!(summary.files, 10);
        assert_eq!(summary.bytes, fs::metadata(&dest).unwrap().len());
        assert_eq!(calls.first(), Some(&(0, 10)));
        assert_eq!(calls.last(), Some(&(10, 10)));
        assert!(
            !tmp.path()
                .join("Notter backup 2026-11-29.zip.partial")
                .exists()
        );

        let zip = read_zip(&dest);
        let names: Vec<&str> = zip.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "Café/",
                "Café/Crème brûlée.md",
                "Empty/",
                "Inbox.md",
                "Work/",
                "Work/Other.md",
                "Work/Projects/",
                "Work/Projects/Deep/",
                "Work/Projects/Deep/Inner.md",
                "Work/Projects/Plan.md",
                "_attachments/",
                "_attachments/chart.png",
                "_attachments/data set.csv",
                "_attachments/my spec.pdf",
                "_attachments/other.png",
                "日本語/",
                "日本語/メモ.md",
            ]
        );
        // Every file comes back byte for byte (links unchanged in a full backup).
        for (name, bytes) in &zip {
            if let Some(bytes) = bytes {
                assert_eq!(bytes, &fs::read(root.join(name)).unwrap(), "{name}");
            }
        }
        assert_eq!(zip["_attachments/chart.png"].as_deref(), Some(&big[..]));

        // Unicode names are stored as UTF-8 and flagged as such (bit 11 of the
        // header's flags), so other zip programs show them right.
        let mut archive = zip::ZipArchive::new(fs::File::open(&dest).unwrap()).unwrap();
        let f = archive.by_name("日本語/メモ.md").unwrap();
        assert_eq!(f.name_raw(), "日本語/メモ.md".as_bytes());
        let at = f.header_start() as usize;
        drop(f);
        let bytes = fs::read(&dest).unwrap();
        assert_eq!(&bytes[at..at + 4], b"PK\x03\x04");
        assert_ne!(
            u16::from_le_bytes([bytes[at + 6], bytes[at + 7]]) & (1 << 11),
            0
        );
    }

    #[test]
    fn folder_zip_takes_its_attachments_and_fixes_their_links() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("notes");
        let big = sample_notes(&root);
        let dest = tmp.path().join("Projects.zip");
        let summary = write_zip(&root, Some("Work/Projects"), &dest, |_, _| {}).unwrap();
        assert_eq!((summary.notes, summary.files), (2, 5));
        let zip = read_zip(&dest);
        let names: Vec<&str> = zip.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "Projects/",
                "Projects/Deep/",
                "Projects/Deep/Inner.md",
                "Projects/Plan.md",
                "_attachments/",
                "_attachments/chart.png",
                "_attachments/data set.csv",
                "_attachments/my spec.pdf",
            ]
        );
        // One folder level less in the zip: one "../" less in the links.
        assert_eq!(
            zip["Projects/Plan.md"].as_deref(),
            Some(&b"# Plan\n\n![chart](../_attachments/chart.png)\n[spec](<../_attachments/my spec.pdf>)\n"[..])
        );
        assert_eq!(
            zip["Projects/Deep/Inner.md"].as_deref(),
            Some(&b"# Inner\n\n[data](../../_attachments/data%20set.csv)\n"[..])
        );
        assert_eq!(zip["_attachments/chart.png"].as_deref(), Some(&big[..]));

        // A top-level folder keeps its links as they are; hidden files stay out.
        let dest = tmp.path().join("Work.zip");
        write_zip(&root, Some("Work"), &dest, |_, _| {}).unwrap();
        let zip = read_zip(&dest);
        assert_eq!(
            zip["Work/Projects/Plan.md"].as_deref(),
            Some(&fs::read(root.join("Work/Projects/Plan.md")).unwrap()[..])
        );
        assert!(zip.contains_key("_attachments/other.png"));
        assert!(!zip.keys().any(|n| n.contains(".notter") || n.contains("~")));

        // Unicode folder names work too.
        let dest = tmp.path().join("u.zip");
        write_zip(&root, Some("日本語"), &dest, |_, _| {}).unwrap();
        assert_eq!(
            read_zip(&dest).keys().collect::<Vec<_>>(),
            ["日本語/", "日本語/メモ.md"]
        );
    }

    #[test]
    fn zips_refuse_bad_places() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("notes");
        sample_notes(&root);
        // Not into the notes folder (the zip would end up in the next backup).
        for dest in [root.join("x.zip"), root.join("Work/x.zip")] {
            assert!(matches!(
                write_zip(&root, None, &dest, |_, _| {}),
                Err(Error::Invalid(_))
            ));
        }
        // Only real folders inside the notes folder.
        let dest = tmp.path().join("x.zip");
        for folder in ["Nope", ".trash", "../notes", "Work/../.git"] {
            assert!(
                write_zip(&root, Some(folder), &dest, |_, _| {}).is_err(),
                "{folder}"
            );
        }
        // A failed zip leaves nothing behind.
        let missing_dir = tmp.path().join("no such dir/x.zip");
        assert!(write_zip(&root, None, &missing_dir, |_, _| {}).is_err());
        assert!(!dest.exists());
    }

    #[test]
    fn daily_backups_keep_the_newest_ten() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("notes");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("A.md"), "# A\n").unwrap();
        let dir = tmp.path().join("Backups");
        fs::create_dir_all(&dir).unwrap();
        // Twelve older backups and a file of the user's own.
        for d in 1..=12 {
            fs::write(
                dir.join(format!("Notter daily backup 2026-11-{d:02}.zip")),
                "old",
            )
            .unwrap();
        }
        fs::write(dir.join("Notter daily backup notes.zip"), "mine").unwrap();
        // A backup made by hand (Back Up All Notes) is never touched.
        fs::write(dir.join("Notter backup 2026-01-01.zip"), "manual").unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let (path, summary) = daily_backup(&root, &dir, day).unwrap();
        assert_eq!(
            path.file_name().unwrap(),
            "Notter daily backup 2026-12-09.zip"
        );
        assert_eq!(summary.notes, 1);
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 12);
        assert_eq!(names[0], "Notter backup 2026-01-01.zip");
        assert_eq!(names[1], "Notter daily backup 2026-11-04.zip");
        assert!(names.contains(&"Notter daily backup notes.zip".to_string()));
        // Again the same day: replaced, nothing else deleted.
        daily_backup(&root, &dir, day).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 12);
        assert!(daily_backup(&root, &tmp.path().join("gone"), day).is_err());
    }
}
