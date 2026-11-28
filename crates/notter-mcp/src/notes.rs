//! The notes library (opened lazily, kept open between tool calls), finding a
//! note from what the model typed, and locked-note detection.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use notter_core::history::Actor;
use notter_core::{HistoryStore, Library, NoteMeta, note};

/// Locks a mutex even if a previous holder panicked (the state is still usable).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The search index file for a notes folder: one per folder, named by a hash
/// of its path, so switching folders in Notter doesn't throw the old one away.
pub fn index_file(index_dir: &Path, notes_dir: &Path) -> PathBuf {
    let hash = blake3::hash(notes_dir.to_string_lossy().as_bytes());
    index_dir.join(format!("{}.sqlite", &hash.to_hex()[..16]))
}

/// Holds the open library for the current notes folder.
pub struct Notes {
    index_dir: Option<PathBuf>,
    history_dir: Option<PathBuf>,
    open: Option<(PathBuf, Library)>,
}

impl Notes {
    /// `history_dir`: Notter's version history folder, so the text a note had
    /// before an AI edit is kept there.
    pub fn new(index_dir: Option<PathBuf>, history_dir: Option<PathBuf>) -> Self {
        Self {
            index_dir,
            history_dir,
            open: None,
        }
    }

    /// Forgets the open library (it is reopened on the next call).
    pub fn reset(&mut self) {
        self.open = None;
    }

    /// The library for `dir`, brought up to date with the folder on disk.
    /// Opens it on first use or when the folder changed in Notter's settings.
    pub fn get(&mut self, dir: &Path) -> Result<&mut Library, String> {
        if !dir.is_dir() {
            // Library::open would create it; a missing folder is more likely an
            // unplugged drive or a stale setting, so don't.
            return Err(format!(
                "The notes folder {} doesn't exist or can't be reached right now. \
                 Check the notes folder in Notter's settings.",
                dir.display()
            ));
        }
        if self.open.as_ref().is_none_or(|(d, _)| d != dir) {
            self.open = None;
            let mut lib = self.open_library(dir)?;
            lib.set_history(self.open_history(dir));
            self.open = Some((dir.to_path_buf(), lib));
        }
        let lib = &mut self.open.as_mut().expect("just opened").1;
        // Incremental: only new or changed files are read.
        if let Err(e) = lib.rescan() {
            // Keep serving what is already indexed.
            eprintln!("notter-mcp: couldn't fully scan {}: {e}", dir.display());
        }
        Ok(lib)
    }

    /// Notter's history for `dir`; edits made here are recorded as AI edits.
    fn open_history(&self, dir: &Path) -> Option<HistoryStore> {
        let history_dir = self.history_dir.as_ref()?;
        match HistoryStore::open_for_folder(history_dir, dir) {
            Ok(mut h) => {
                h.set_actor(Actor::Ai);
                Some(h)
            }
            Err(e) => {
                eprintln!(
                    "notter-mcp: couldn't open Notter's version history in {} ({e}); \
                     earlier versions of edited notes won't be kept",
                    history_dir.display()
                );
                None
            }
        }
    }

    fn open_library(&self, dir: &Path) -> Result<Library, String> {
        if let Some(index_dir) = &self.index_dir {
            let path = index_file(index_dir, dir);
            match Library::open(dir, &path) {
                Ok(lib) => return Ok(lib),
                Err(e) => eprintln!(
                    "notter-mcp: couldn't open the search index {} ({e}); using a temporary one",
                    path.display()
                ),
            }
        }
        Library::open_in_memory(dir)
            .map_err(|e| format!("Couldn't open the notes folder {}: {e}", dir.display()))
    }
}

// ---------------------------------------------------------------------------
// Locked notes
// ---------------------------------------------------------------------------

/// Is this note password-locked in Notter? Locked notes have `locked: true` in
/// their front matter and an encrypted body.
///
/// The one place that decides it: once notter-core has a `NoteMeta.locked`
/// field, return that here instead of reading the file.
pub fn is_locked(lib: &Library, meta: &NoteMeta) -> bool {
    // The index knows; the file check also covers a file changed since the last scan.
    meta.locked
        || lib
            .read_raw(&meta.id)
            .is_ok_and(|text| front_matter_says_locked(&text))
}

/// Looks for a top-level `locked: true` line in the file's front matter.
/// (Reads the raw text so it doesn't depend on which keys note.rs manages.)
pub fn front_matter_says_locked(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next() != Some("---") {
        return false;
    }
    let mut locked = false;
    for line in lines {
        let t = line.trim_end();
        if t == "---" || t == "..." {
            return locked;
        }
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.trim() == "locked"
        {
            let v = value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
            locked = matches!(v.as_str(), "true" | "yes" | "on");
        }
    }
    // No closing line: not front matter at all.
    false
}

// ---------------------------------------------------------------------------
// Finding a note
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Found<'a> {
    One(&'a NoteMeta),
    /// Several notes match (e.g. the same title).
    Many(Vec<&'a NoteMeta>),
    /// Nothing matched; titles containing the text, as suggestions.
    Nothing(Vec<&'a NoteMeta>),
}

fn newest_first(v: &mut [&NoteMeta]) {
    v.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
}

fn one_or_many(mut v: Vec<&NoteMeta>) -> Option<Found<'_>> {
    newest_first(&mut v);
    match v.len() {
        0 => None,
        1 => Some(Found::One(v[0])),
        _ => Some(Found::Many(v)),
    }
}

/// Notes whose file path is `query` ("Work/Plan.md"; ".md" and case optional).
fn by_path<'a>(metas: &[&'a NoteMeta], query: &str) -> Option<Found<'a>> {
    let path = query.replace('\\', "/");
    let path = path.trim_start_matches("./").trim_start_matches('/');
    let with_md = if path.to_ascii_lowercase().ends_with(".md") {
        path.to_string()
    } else {
        format!("{path}.md")
    };
    if let Some(m) = metas.iter().find(|m| m.path == path || m.path == with_md) {
        return Some(Found::One(m));
    }
    let (path, with_md) = (path.to_lowercase(), with_md.to_lowercase());
    one_or_many(
        metas
            .iter()
            .copied()
            .filter(|m| {
                let p = m.path.to_lowercase();
                p == path || p == with_md
            })
            .collect(),
    )
}

/// Finds a note by id, by path inside the notes folder ("Work/Plan.md") or by
/// title (case-insensitive, exact). Notes in Recently Deleted only match by
/// title when no other note does.
pub fn find_note<'a>(metas: &[&'a NoteMeta], query: &str) -> Found<'a> {
    let q = query.trim();
    if q.is_empty() {
        return Found::Nothing(Vec::new());
    }
    if let Some(m) = metas.iter().find(|m| m.id.eq_ignore_ascii_case(q)) {
        return Found::One(m);
    }
    let looks_like_path = q.contains(['/', '\\']) || q.to_ascii_lowercase().ends_with(".md");
    if looks_like_path && let Some(found) = by_path(metas, q) {
        return found;
    }

    // Titles are plain text: also try the query with Markdown removed ("# Plan").
    let wanted = [q.to_lowercase(), note::strip_line(q).to_lowercase()];
    let by_title: Vec<&NoteMeta> = metas
        .iter()
        .copied()
        .filter(|m| !m.title.is_empty() && wanted.contains(&m.title.to_lowercase()))
        .collect();
    let live: Vec<&NoteMeta> = by_title
        .iter()
        .copied()
        .filter(|m| m.deleted.is_none())
        .collect();
    if let Some(found) = one_or_many(if live.is_empty() { by_title } else { live }) {
        return found;
    }
    // A file name that differs from the title ("Notes from May" for "Notes from May.md").
    if !looks_like_path && let Some(found) = by_path(metas, q) {
        return found;
    }

    let needle = &wanted[1];
    let mut similar: Vec<&NoteMeta> = metas
        .iter()
        .copied()
        .filter(|m| {
            m.deleted.is_none() && !needle.is_empty() && m.title.to_lowercase().contains(needle)
        })
        .collect();
    newest_first(&mut similar);
    similar.truncate(5);
    Found::Nothing(similar)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, path: &str, title: &str, updated: i64) -> NoteMeta {
        NoteMeta {
            id: id.into(),
            path: path.into(),
            folder: path
                .rsplit_once('/')
                .map(|(d, _)| d.to_string())
                .unwrap_or_default(),
            title: title.into(),
            preview: String::new(),
            created: 0,
            updated,
            pinned: false,
            deleted: None,
            math: None,
            locked: false,
            flags: 0,
            mtime: 0,
            size: 0,
            hash: String::new(),
        }
    }

    fn ids(found: Found) -> Vec<String> {
        match found {
            Found::One(m) => vec![m.id.clone()],
            Found::Many(v) => v.into_iter().map(|m| m.id.clone()).collect(),
            Found::Nothing(_) => Vec::new(),
        }
    }

    #[test]
    fn finds_by_id_path_and_title() {
        let a = meta("01AAA", "Work/Plan.md", "Plan", 1);
        let b = meta("01BBB", "Plan.md", "Plan", 2);
        let c = meta("01CCC", "Shopping list.md", "Shopping list", 3);
        let mut d = meta("01DDD", ".trash/Old idea.md", "Old idea", 4);
        d.deleted = Some(5);
        let e = meta("01EEE", "Ideas/Old idea.md", "Old idea", 0);
        let all = [&a, &b, &c, &d, &e];

        assert_eq!(find_note(&all, "01AAA"), Found::One(&a));
        assert_eq!(find_note(&all, "01aaa"), Found::One(&a));
        assert_eq!(find_note(&all, "Work/Plan.md"), Found::One(&a));
        assert_eq!(find_note(&all, "Work\\Plan"), Found::One(&a));
        assert_eq!(find_note(&all, "/work/plan.md"), Found::One(&a));
        assert_eq!(find_note(&all, "shopping LIST"), Found::One(&c));
        assert_eq!(find_note(&all, "# Shopping list"), Found::One(&c));
        // Same title twice: ambiguous, newest first.
        assert_eq!(ids(find_note(&all, "plan")), vec!["01BBB", "01AAA"]);
        // A live note wins over one in Recently Deleted…
        assert_eq!(find_note(&all, "Old idea"), Found::One(&e));
        // …but deleted notes are still reachable by path or id.
        assert_eq!(find_note(&all, ".trash/Old idea.md"), Found::One(&d));
        assert_eq!(find_note(&[&d], "old idea"), Found::One(&d));
        // A file name that isn't the title.
        let f = meta("01FFF", "Notes from May.md", "Trip to Rome", 1);
        assert_eq!(find_note(&[&f], "notes from may"), Found::One(&f));
    }

    #[test]
    fn not_found_suggests_similar_titles() {
        let a = meta("01AAA", "Shopping list.md", "Shopping list", 1);
        let b = meta("01BBB", "Shopping ideas.md", "Shopping ideas", 2);
        let c = meta("01CCC", "Other.md", "Other", 3);
        match find_note(&[&a, &b, &c], "shopping") {
            Found::Nothing(similar) => assert_eq!(similar, vec![&b, &a]),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(find_note(&[&a], "  "), Found::Nothing(Vec::new()));
    }

    #[test]
    fn locked_front_matter() {
        assert!(front_matter_says_locked(
            "---\nid: X\nlocked: true\npinned: false\n---\nU2FsdGVk"
        ));
        assert!(front_matter_says_locked(
            "\u{feff}---\r\nlocked: \"yes\"\r\n---\r\nx"
        ));
        assert!(!front_matter_says_locked(
            "---\nid: X\nlocked: false\n---\nbody"
        ));
        assert!(!front_matter_says_locked("---\nid: X\n---\nlocked: true\n"));
        assert!(!front_matter_says_locked(
            "---\nnotes:\n  locked: true\n---\n"
        ));
        assert!(!front_matter_says_locked("locked: true\n"));
        // Never closed: that's a horizontal rule, not front matter.
        assert!(!front_matter_says_locked("---\nlocked: true\n"));
    }

    #[test]
    fn index_file_name_is_stable() {
        let f = index_file(Path::new("/idx"), Path::new("/home/me/Notes"));
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name.len(), 16 + ".sqlite".len());
        assert!(name[..16].chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(
            f,
            index_file(Path::new("/idx"), Path::new("/home/me/Notes"))
        );
        assert_ne!(
            f,
            index_file(Path::new("/idx"), Path::new("/home/me/Other"))
        );
    }
}
