//! Security hardening of the core (S3): renames that only change case, links
//! (symbolic links, junctions) in the notes folder, size limits, and deleted
//! text that must not stay readable in the databases.

use std::fs;
use std::path::Path;

use notter_core::Library;
use notter_core::history::{HistoryStore, MAX_NOTE_HISTORY_BYTES, Prev, Reason};
use notter_core::library::{scan, scan_paths};

fn lib(dir: &Path) -> Library {
    Library::open_in_memory(dir.join("notes")).unwrap()
}

/// Does this folder tell "a.md" and "A.md" apart (Linux, Android)?
fn case_sensitive(dir: &Path) -> bool {
    let probe = dir.join("case-probe.tmp");
    fs::write(&probe, "x").unwrap();
    let sensitive = !dir.join("CASE-PROBE.tmp").exists();
    fs::remove_file(probe).unwrap();
    sensitive
}

// ---- C5: a rename that only changes case ------------------------------------------

#[test]
fn case_only_rename_never_replaces_another_note() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let root = tmp.path().join("notes");
    if !case_sensitive(&root) {
        eprintln!("skipped: this drive doesn't tell todo.md and Todo.md apart");
        return;
    }
    let a = l.create("", "# todo\n\nnote A\n").unwrap();
    assert_eq!(a.path, "todo.md");
    // Another program (or a sync tool) puts "Todo.md" next to it.
    let b_text = "---\nid: 01NOTEB\n---\n# Todo\n\nnote B\n";
    fs::write(root.join("Todo.md"), b_text).unwrap();

    // Not indexed yet: A's case-only rename must not land on B's file.
    let a = l.save_body(&a.id, "# Todo\n\nnote A\n").unwrap();
    assert_ne!(a.path, "Todo.md");
    assert_eq!(a.path, "Todo 2.md");
    assert_eq!(fs::read_to_string(root.join("Todo.md")).unwrap(), b_text);

    // Indexed: still two separate notes and files.
    l.rescan().unwrap();
    assert_eq!(l.len(), 2);
    let b = l.get("01NOTEB").unwrap().clone();
    assert_eq!(b.path, "Todo.md");
    let c = l.create("", "# tODO\n\nnote C\n").unwrap();
    let c = l.save_body(&c.id, "# TODO\n\nnote C\n").unwrap();
    assert!(c.path != "Todo.md" && c.path != "Todo 2.md", "{}", c.path);
    assert_eq!(l.read("01NOTEB").unwrap().body, "# Todo\n\nnote B\n");
    assert!(l.read(&a.id).unwrap().body.contains("note A"));
    assert!(l.read(&c.id).unwrap().body.contains("note C"));

    // With nothing in the way, a case-only rename keeps the name as typed.
    let d = l.create("", "# plan\n").unwrap();
    let d = l.save_body(&d.id, "# Plan\n").unwrap();
    assert_eq!(d.path, "Plan.md");
    assert!(!root.join("plan.md").exists());
}

// ---- C6: links in the notes folder ------------------------------------------------

#[cfg(unix)]
mod links {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::time::{Duration, Instant};

    #[test]
    fn deleting_a_folder_never_follows_links() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let root = tmp.path().join("notes");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(outside.join("empty/deeper")).unwrap();
        let work = l.create_folder("", "Work").unwrap();
        l.create(&work, "# Plan\n").unwrap();
        fs::create_dir_all(root.join("Work/sub")).unwrap();
        symlink(&outside, root.join("Work/sub/elsewhere")).unwrap();
        // Two links to the folder itself: following them would walk for ever.
        symlink(".", root.join("Work/a")).unwrap();
        symlink(".", root.join("Work/b")).unwrap();

        let start = Instant::now();
        l.delete_folder("Work").unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        // Nothing outside was touched, and the folder holding links stays.
        assert!(outside.join("empty/deeper").is_dir());
        assert!(fs::symlink_metadata(root.join("Work/sub/elsewhere")).is_ok());
        // The note itself went to Recently Deleted.
        assert!(l.list().iter().all(|m| m.deleted.is_some()));
    }

    #[test]
    fn deleting_a_folder_that_is_a_link_leaves_its_target_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let root = tmp.path().join("notes");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(outside.join("empty")).unwrap();
        symlink(&outside, root.join("Linked")).unwrap();
        let _ = l.delete_folder("Linked");
        assert!(outside.join("empty").is_dir());
    }

    #[test]
    fn the_watcher_never_reads_or_replaces_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let root = tmp.path().join("notes");
        let secret = tmp.path().join("credentials");
        let secret_text = "[default]\naws_secret_access_key = SECRET\n";
        fs::write(&secret, secret_text).unwrap();
        symlink(&secret, root.join("x.md")).unwrap();

        let r = scan_paths(&root, &[root.join("x.md")], &l.stat_snapshot()).unwrap();
        let ch = l.apply_scan(r).unwrap();
        assert!(ch.changed.is_empty());
        assert_eq!(l.len(), 0);
        // No front matter was added: the target is untouched and the link is still a link.
        assert_eq!(fs::read_to_string(&secret).unwrap(), secret_text);
        assert!(
            fs::symlink_metadata(root.join("x.md"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // The full scan agrees.
        l.apply_scan(scan(&root, &l.stat_snapshot())).unwrap();
        assert_eq!(l.len(), 0);
        assert!(l.search("SECRET").unwrap().is_empty());
    }

    #[test]
    fn a_note_replaced_by_a_link_is_forgotten() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let root = tmp.path().join("notes");
        let a = l.create("", "# A\n\nhello\n").unwrap();
        let secret = tmp.path().join("secret.txt");
        fs::write(&secret, "SECRET").unwrap();
        fs::remove_file(root.join("A.md")).unwrap();
        symlink(&secret, root.join("A.md")).unwrap();
        let r = scan_paths(&root, &[root.join("A.md")], &l.stat_snapshot()).unwrap();
        let ch = l.apply_scan(r).unwrap();
        assert_eq!(ch.removed, vec![a.id]);
        assert_eq!(fs::read_to_string(&secret).unwrap(), "SECRET");
    }

    #[test]
    fn folder_zip_only_takes_attachments_inside_the_notes_folder() {
        use notter_core::archive::write_zip;
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let root = tmp.path().join("notes");
        let secret = tmp.path().join("id_ed25519");
        fs::write(&secret, "PRIVATE KEY").unwrap();
        fs::create_dir_all(root.join("_attachments")).unwrap();
        fs::write(root.join("_attachments/ok.png"), "png").unwrap();
        symlink(&secret, root.join("_attachments/evil.png")).unwrap();
        let work = l.create_folder("", "Work").unwrap();
        l.create(
            &work,
            "# Plan\n\n![a](../_attachments/ok.png) ![b](../_attachments/evil.png)\n",
        )
        .unwrap();

        let dest = tmp.path().join("work.zip");
        write_zip(&root, Some("Work"), &dest, |_, _| {}).unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(&dest).unwrap()).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect();
        assert!(
            names.contains(&"_attachments/ok.png".to_string()),
            "{names:?}"
        );
        assert!(!names.iter().any(|n| n.contains("evil")), "{names:?}");
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let mut s = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut s).unwrap();
            assert!(!String::from_utf8_lossy(&s).contains("PRIVATE KEY"));
        }

        // A folder that is itself a link to somewhere else isn't exported.
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("x.md"), "outside").unwrap();
        symlink(&outside, root.join("Linked")).unwrap();
        assert!(write_zip(&root, Some("Linked"), &tmp.path().join("l.zip"), |_, _| {}).is_err());
    }
}

#[test]
fn folder_zip_refuses_drive_names() {
    use notter_core::archive::write_zip;
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let root = tmp.path().join("notes");
    l.create_folder("", "Work").unwrap();
    for bad in ["C:", "C:/Work", "Work/a:b", "..", "Work/../.."] {
        assert!(
            write_zip(&root, Some(bad), &tmp.path().join("x.zip"), |_, _| {}).is_err(),
            "{bad}"
        );
    }
    assert!(write_zip(&root, Some("Work"), &tmp.path().join("x.zip"), |_, _| {}).is_ok());
}

// ---- C11: size limits -----------------------------------------------------------

const MB: usize = 1024 * 1024;

#[test]
fn notes_over_10_mb_are_neither_read_nor_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let root = tmp.path().join("notes");
    let a = l.create("", "# Big\n\nsmall for now\n").unwrap();
    // Another program makes the file huge.
    let big = format!(
        "{}\n{}",
        fs::read_to_string(root.join("Big.md")).unwrap(),
        "x".repeat(11 * MB)
    );
    fs::write(root.join("Big.md"), &big).unwrap();

    assert!(l.read(&a.id).is_err());
    assert!(l.read_raw(&a.id).is_err());
    // Changing it would mean writing a note rebuilt without its text: refused.
    assert!(l.set_pinned(&a.id, true).is_err());
    assert!(l.save_body(&a.id, "# Big\n\nedited\n").is_err());
    assert!(l.duplicate(&a.id).is_err());
    assert!(l.trash(&a.id).is_err());
    assert_eq!(
        fs::read_to_string(root.join("Big.md")).unwrap().len(),
        big.len()
    );
}

#[test]
fn a_note_that_grows_past_10_mb_leaves_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let root = tmp.path().join("notes");
    let a = l.create("", "# Log\n\nfindme\n").unwrap();
    assert_eq!(l.search("findme").unwrap().len(), 1);
    let big = format!("# Log\n\nfindme\n{}", "y".repeat(11 * MB));
    fs::write(root.join("Log.md"), big).unwrap();
    let r = scan_paths(&root, &[root.join("Log.md")], &l.stat_snapshot()).unwrap();
    let ch = l.apply_scan(r).unwrap();
    assert_eq!(ch.removed, vec![a.id.clone()]);
    assert!(l.get(&a.id).is_none());
    assert!(l.search("findme").unwrap().is_empty());
    // Back under the limit: it comes back.
    fs::write(root.join("Log.md"), "# Log\n\nfindme again\n").unwrap();
    let r = scan_paths(&root, &[root.join("Log.md")], &l.stat_snapshot()).unwrap();
    l.apply_scan(r).unwrap();
    assert_eq!(l.len(), 1);
}

#[test]
fn notes_over_10_mb_are_not_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let a = l.create("", "# Paste\n").unwrap();
    let huge = format!("# Paste\n\n{}", "z".repeat(10 * MB + 1));
    assert!(l.save_body(&a.id, &huge).is_err());
    assert!(l.create("", &huge).is_err());
    assert_eq!(l.read(&a.id).unwrap().body, "# Paste\n");
}

#[test]
fn one_notes_history_has_a_size_limit() {
    let mut h = HistoryStore::open_in_memory().unwrap();
    let t = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(1_800_000_000_000));
    let clock = t.clone();
    h.set_clock(move || clock.load(std::sync::atomic::Ordering::SeqCst));
    let size = 7 * MB;
    for i in 0..9 {
        t.fetch_add(60 * 60 * 1000, std::sync::atomic::Ordering::SeqCst);
        let text = format!(
            "---\nid: BIG\n---\n# v{i}\n{}",
            char::from(b'a' + i as u8).to_string().repeat(size)
        );
        assert!(h.snapshot("BIG", &text, Reason::Edit).unwrap());
    }
    let versions = h.list("BIG").unwrap();
    let total: u64 = versions.iter().map(|v| v.size).sum();
    assert!(total <= MAX_NOTE_HISTORY_BYTES, "{total}");
    assert_eq!(versions.len(), 7);
    // The newest are the ones kept.
    assert_eq!(versions[0].title, "v8");
    assert_eq!(versions[6].title, "v2");
    // Small notes are unaffected (the 200-version limit applies there).
    for i in 0..30 {
        t.fetch_add(1000, std::sync::atomic::Ordering::SeqCst);
        h.snapshot("SMALL", &format!("# small {i}\n"), Reason::Edit)
            .unwrap();
    }
    assert_eq!(h.list("SMALL").unwrap().len(), 30);
}

// ---- C12: no readable copy after locking -----------------------------------------------

/// Is `needle` anywhere in the database file or its journal?
fn on_disk(db: &Path, needle: &str) -> bool {
    let mut found = false;
    for suffix in ["", "-wal", "-journal"] {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        if let Ok(bytes) = fs::read(Path::new(&p)) {
            found |= bytes.windows(needle.len()).any(|w| w == needle.as_bytes());
        }
    }
    found
}

#[test]
fn locking_leaves_no_plain_text_in_the_history_file() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("history.sqlite");
    let h = HistoryStore::open(&db).unwrap();
    let secret = "THE-SECRET-PLAN-4711";
    let plain = format!("---\nid: N1\n---\n# Plans\n\n{secret}\n");
    h.record_change("N1", "Plans.md", Prev::None, &plain, Reason::Edit)
        .unwrap();
    h.snapshot("N1", &format!("{plain}more {secret}\n"), Reason::Sync)
        .unwrap();
    assert!(
        on_disk(&db, secret),
        "the test needs the text on disk first"
    );

    // The note gets locked: its plain versions are deleted.
    let locked = "---\nid: N1\nlocked: true\n---\n# Plans\n\nnotter-locked:v1:AAAA\n";
    h.record_change("N1", "Plans.md", Prev::Text(&plain), locked, Reason::Edit)
        .unwrap();
    assert!(h.list("N1").unwrap().iter().all(|v| v.locked));
    assert!(!on_disk(&db, secret), "plain text left in the history file");
    // Still a working database.
    drop(h);
    let h = HistoryStore::open(&db).unwrap();
    assert_eq!(h.list("N1").unwrap().len(), 1);

    // The same through `forget_unlocked` (used when a note is locked in the app).
    h.snapshot("N2", &format!("# Other\n\n{secret}-2\n"), Reason::Edit)
        .unwrap();
    assert!(on_disk(&db, &format!("{secret}-2")));
    assert_eq!(h.forget_unlocked("N2").unwrap(), 1);
    assert!(!on_disk(&db, &format!("{secret}-2")));
}

#[test]
fn the_search_index_zeroes_removed_text() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.sqlite");
    let mut l = Library::open(tmp.path().join("notes"), &index).unwrap();
    let secret = "UNIQUE-WORD-ZEBRA-9183";
    let a = l.create("", &format!("# Diary\n\n{secret}\n")).unwrap();
    assert!(
        on_disk(&index, secret),
        "the test needs the text on disk first"
    );
    l.purge(&a.id).unwrap();
    // The text of a removed note isn't left in the database's free space
    // (closing moves the journal into the database).
    drop(l);
    assert!(
        !on_disk(&index, secret),
        "removed text still in the index file"
    );
}

// ---- Note ids that can't be names --------------------------------------------------

#[test]
fn unusable_note_ids_get_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let root = tmp.path().join("notes");
    fs::create_dir_all(&root).unwrap();
    let long = "a".repeat(65);
    let bad = ["..", "a/b", "tab\there", "has space", long.as_str()];
    for (i, id) in bad.iter().enumerate() {
        fs::write(
            root.join(format!("n{i}.md")),
            format!("---\nid: {id}\n---\n# Note {i}\n"),
        )
        .unwrap();
    }
    // A good one (and the longest allowed) is kept.
    let ok = format!("01OK_-{}", "b".repeat(58));
    fs::write(root.join("ok.md"), format!("---\nid: {ok}\n---\n# OK\n")).unwrap();
    l.rescan().unwrap();
    assert_eq!(l.len(), bad.len() + 1);
    assert!(l.get(&ok).is_some());
    let mut ids: Vec<String> = l.metas().map(|m| m.id.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), bad.len() + 1);
    for m in l.metas() {
        assert!(
            (1..=64).contains(&m.id.len())
                && m.id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "{:?}",
            m.id
        );
        // Written into the file too, so it stays.
        let text = fs::read_to_string(root.join(&m.path)).unwrap();
        assert!(text.contains(&format!("id: {}", m.id)), "{text}");
    }
    // The same bad id gets the same new one in another library (another device).
    let tmp2 = tempfile::tempdir().unwrap();
    let mut l2 = lib(tmp2.path());
    fs::create_dir_all(tmp2.path().join("notes")).unwrap();
    fs::write(
        tmp2.path().join("notes/n0.md"),
        "---\nid: ..\n---\n# Note 0\n",
    )
    .unwrap();
    l2.rescan().unwrap();
    let id2 = l2.metas().next().unwrap().id.clone();
    assert!(l.get(&id2).is_some(), "{id2}");
}
