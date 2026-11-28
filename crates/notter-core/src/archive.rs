//! "Export everything as .zip" and "Import a folder of .md files".

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::library::{Library, clean_folder};
use crate::names::{is_reserved_dir_name, safe_name, unique_file_name};
use crate::{Error, Result, TRASH_DIR};

const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif", "heic",
];

fn ext_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Zips the notes folder (notes, folders and attachments; not Recently Deleted
/// or hidden files). Returns the number of notes written.
pub fn export_zip(root: &Path, dest: &Path) -> Result<usize> {
    if dest.starts_with(root) {
        return Err(Error::Invalid(
            "Choose a place outside the notes folder for the export.".into(),
        ));
    }
    let tmp = dest.with_extension("zip.partial");
    let file = fs::File::create(&tmp)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let dir_opts = opts.unix_permissions(0o755);
    let mut notes = 0;
    let walker = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'));
    for entry in walker {
        let entry = entry.map_err(|e| Error::Other(e.to_string()))?;
        if entry.depth() == 0 {
            continue;
        }
        let rel: String = entry
            .path()
            .strip_prefix(root)
            .expect("inside root")
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if entry.file_type().is_dir() {
            zip.add_directory(format!("{rel}/"), dir_opts)
                .map_err(|e| Error::Other(e.to_string()))?;
        } else if entry.file_type().is_file() {
            zip.start_file(&rel, opts)
                .map_err(|e| Error::Other(e.to_string()))?;
            zip.write_all(&fs::read(entry.path())?)?;
            if ext_of(&rel) == "md" {
                notes += 1;
            }
        }
    }
    zip.finish().map_err(|e| Error::Other(e.to_string()))?;
    fs::rename(&tmp, dest)?;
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
}
