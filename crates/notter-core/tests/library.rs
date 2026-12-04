//! End-to-end tests of the notes library against a real temporary folder.

use std::fs;
use std::path::Path;

use notter_core::{Library, note};

fn lib(dir: &Path) -> Library {
    Library::open_in_memory(dir.join("notes")).unwrap()
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join("notes").join(rel)).unwrap()
}

#[test]
fn create_save_and_rename_follow_title() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let m = l.create("", "").unwrap();
    assert_eq!(m.path, "New Note.md");
    assert_eq!(m.title, "");

    let m = l.save_body(&m.id, "# Shopping\n\n* Milk\n").unwrap();
    assert_eq!(m.path, "Shopping.md");
    assert_eq!(m.title, "Shopping");
    assert_eq!(m.preview, "Milk");
    assert!(!tmp.path().join("notes/New Note.md").exists());

    let text = read(tmp.path(), "Shopping.md");
    let parsed = note::parse(&text);
    assert_eq!(parsed.fm.id.as_deref(), Some(m.id.as_str()));
    assert_eq!(parsed.body, "# Shopping\n\n* Milk\n");
    assert!(text.starts_with("---\nid: "));

    // Same title on a second note gets a de-duplicated file name.
    let m2 = l.create("", "# Shopping\n").unwrap();
    assert_eq!(m2.path, "Shopping 2.md");
    // Editing the body of the second note keeps its name.
    let m2 = l.save_body(&m2.id, "# Shopping\n\nmore").unwrap();
    assert_eq!(m2.path, "Shopping 2.md");
    // Case-only title change renames in place, without a " 2" suffix.
    let m = l.save_body(&m.id, "# shopping\n\n* Milk\n").unwrap();
    assert_eq!(m.path, "shopping.md");

    // Saving identical text doesn't touch the file.
    let before = read(tmp.path(), "shopping.md");
    l.save_body(&m.id, "# shopping\n\n* Milk\n").unwrap();
    assert_eq!(read(tmp.path(), "shopping.md"), before);
}

#[test]
fn pin_move_trash_restore_purge() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let work = l.create_folder("", "Work").unwrap();
    let m = l
        .create(&work, "# Plan\n\n![img](../_attachments/a.png)\n")
        .unwrap();
    assert_eq!(m.path, "Work/Plan.md");
    assert_eq!(m.folder, "Work");

    let m = l.set_pinned(&m.id, true).unwrap();
    assert!(m.pinned);
    assert!(read(tmp.path(), "Work/Plan.md").contains("pinned: true"));

    // Move to the top level: the attachment link is rewritten for the new depth.
    let m = l.move_note(&m.id, "").unwrap();
    assert_eq!(m.path, "Plan.md");
    assert!(read(tmp.path(), "Plan.md").contains("](_attachments/a.png)"));

    // Trash: file goes to .trash and remembers where it came from.
    let m = l.move_note(&m.id, "Work").unwrap();
    let m = l.trash(&m.id).unwrap();
    assert_eq!(m.path, ".trash/Plan.md");
    assert_eq!(m.folder, "Work");
    assert!(m.deleted.is_some());
    let text = read(tmp.path(), ".trash/Plan.md");
    assert!(text.contains("deleted: ") && text.contains("folder: Work"));

    // Restore puts it back (recreating the folder if needed).
    fs::remove_dir_all(tmp.path().join("notes/Work")).unwrap();
    let m = l.restore(&m.id).unwrap();
    assert_eq!(m.path, "Work/Plan.md");
    assert!(m.deleted.is_none());
    let text = read(tmp.path(), "Work/Plan.md");
    assert!(!text.contains("deleted:") && !text.contains("folder:"));
    assert!(text.contains("](../_attachments/a.png)"));

    // Purge after expiry.
    l.trash(&m.id).unwrap();
    assert!(l.purge_expired(30).unwrap().is_empty());
    assert_eq!(l.purge_expired(-1).unwrap(), vec![m.id.clone()]);
    assert!(l.get(&m.id).is_none());
    assert!(!tmp.path().join("notes/.trash/Plan.md").exists());
}

#[test]
fn folders_rename_move_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let a = l.create_folder("", "Projects").unwrap();
    let b = l.create_folder(&a, "Garden").unwrap();
    assert_eq!(b, "Projects/Garden");
    assert_eq!(l.create_folder("", "projects").unwrap(), "projects 2");
    let n = l
        .create(&b, "# Seeds\n\n![p](../../_attachments/p.png)")
        .unwrap();
    assert_eq!(n.path, "Projects/Garden/Seeds.md");

    let renamed = l.rename_folder("Projects", "Hobbies").unwrap();
    assert_eq!(renamed, "Hobbies");
    let n = l.get(&n.id).unwrap().clone();
    assert_eq!(n.path, "Hobbies/Garden/Seeds.md");
    assert_eq!(n.folder, "Hobbies/Garden");
    assert!(l.folders().contains(&"Hobbies/Garden".to_string()));

    // Move the subfolder to the top level: depth changes, links get fixed.
    let moved = l.move_folder("Hobbies/Garden", "").unwrap();
    assert_eq!(moved, "Garden");
    assert!(read(tmp.path(), "Garden/Seeds.md").contains("](../_attachments/p.png)"));
    assert!(l.move_folder("Garden", "Garden").is_err());

    // Delete folder: notes go to Recently Deleted, the folder disappears.
    let trashed = l.delete_folder("Garden").unwrap();
    assert_eq!(trashed, vec![n.id.clone()]);
    assert!(!tmp.path().join("notes/Garden").exists());
    assert!(!l.folders().contains(&"Garden".to_string()));
    let n = l.get(&n.id).unwrap();
    assert_eq!(n.folder, "Garden");
    assert!(n.deleted.is_some());
}

#[test]
fn scan_adopts_external_files_and_handles_copies() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    fs::create_dir_all(root.join("Inbox")).unwrap();
    fs::create_dir_all(root.join("_attachments")).unwrap();
    fs::create_dir_all(root.join(".hidden")).unwrap();
    fs::write(
        root.join("Inbox/From editor.md"),
        "# Written elsewhere\n\nhello\n",
    )
    .unwrap();
    fs::write(root.join("_attachments/x.md"), "not a note").unwrap();
    fs::write(root.join(".hidden/y.md"), "not a note").unwrap();
    fs::write(root.join("readme.txt"), "not a note").unwrap();

    let mut l = lib(tmp.path());
    let changes = l.rescan().unwrap();
    assert_eq!(changes.changed.len(), 1);
    assert_eq!(l.folders(), vec!["Inbox".to_string()]);
    let m = l.list().pop().unwrap();
    assert_eq!(m.title, "Written elsewhere");
    // Front matter was added, body untouched.
    let text = read(tmp.path(), "Inbox/From editor.md");
    assert!(text.starts_with("---\nid: "));
    assert!(text.ends_with("---\n# Written elsewhere\n\nhello\n"));

    // A second scan with nothing changed reports nothing.
    assert!(l.rescan().unwrap().is_empty());

    // A copy of the file (same id) gets its own id.
    fs::copy(
        root.join("Inbox/From editor.md"),
        root.join("Inbox/Copy.md"),
    )
    .unwrap();
    let changes = l.rescan().unwrap();
    assert_eq!(changes.changed.len(), 1);
    assert_eq!(l.len(), 2);
    let ids: std::collections::HashSet<_> = l.list().into_iter().map(|m| m.id).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&m.id), "original keeps its id");

    // Renamed outside the app: same note, new path.
    fs::rename(root.join("Inbox/Copy.md"), root.join("Inbox/Renamed.md")).unwrap();
    let changes = l.rescan().unwrap();
    assert!(changes.removed.is_empty());
    assert_eq!(l.len(), 2);
    assert!(l.list().iter().any(|m| m.path == "Inbox/Renamed.md"));

    // Deleted outside the app: forgotten.
    fs::remove_file(root.join("Inbox/Renamed.md")).unwrap();
    let changes = l.rescan().unwrap();
    assert_eq!(changes.removed.len(), 1);
    assert_eq!(l.len(), 1);
}

#[test]
fn external_edit_is_picked_up_and_updated_bumped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let m = l.create("", "# Hello\n").unwrap();
    let path = tmp.path().join("notes/Hello.md");
    let text = fs::read_to_string(&path).unwrap();
    // Simulate an editor changing the body a bit later.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    fs::write(
        &path,
        text.replace("# Hello\n", "# Hello\n\nedited outside\n"),
    )
    .unwrap();
    let changes = l.rescan().unwrap();
    assert_eq!(changes.changed, vec![m.id.clone()]);
    let after = l.get(&m.id).unwrap();
    assert_eq!(after.preview, "edited outside");
    assert!(after.updated > m.updated, "updated should move forward");
    assert_eq!(l.read(&m.id).unwrap().body, "# Hello\n\nedited outside\n");
    // And the app's own write isn't seen as a change afterwards.
    assert!(l.rescan().unwrap().is_empty());
}

#[test]
fn index_survives_reopen_and_search_works() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("data/index.sqlite");
    let id;
    {
        let mut l = Library::open(tmp.path().join("notes"), &db).unwrap();
        id = l
            .create("", "# Crème brûlée\n\nRecipe with vanilla")
            .unwrap()
            .id;
        l.create("", "# Other\n\nnothing here").unwrap();
    }
    let mut l = Library::open(tmp.path().join("notes"), &db).unwrap();
    assert_eq!(l.len(), 2, "loaded from the index without scanning");
    assert!(l.rescan().unwrap().is_empty());
    let hits = l.search("creme").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, id);
    assert!(hits[0].title_match);
    assert_eq!(l.search("vani").unwrap()[0].id, id);
}

#[test]
fn write_raw_places_by_hint_and_keeps_text_exact() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let text = "---\nid: 01TESTID\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-02T00:00:00Z\npinned: false\n---\n# From phone\n";
    let m = l.write_raw("Phone/From phone.md", text).unwrap();
    assert_eq!(m.path, "Phone/From phone.md");
    assert_eq!(read(tmp.path(), "Phone/From phone.md"), text);
    assert_eq!(l.read_raw("01TESTID").unwrap(), text);

    // Same id, new title + trashed: moves into .trash with the new name.
    let text2 = "---\nid: 01TESTID\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-03T00:00:00Z\npinned: false\ndeleted: 2026-01-03T00:00:00Z\nfolder: Phone\n---\n# Renamed\n";
    let m = l.write_raw(".trash/Renamed.md", text2).unwrap();
    assert_eq!(m.path, ".trash/Renamed.md");
    assert!(!tmp.path().join("notes/Phone/From phone.md").exists());
    assert_eq!(l.len(), 1);
    // Hints can't escape the notes folder.
    let text3 = text.replace("01TESTID", "01OTHER");
    let m = l.write_raw("../../etc/x.md", &text3).unwrap();
    assert_eq!(m.path, "etc/From phone.md");
}

#[test]
fn attachments() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let f = l.create_folder("", "Trips").unwrap();
    let m = l.create(&f, "# Rome\n").unwrap();
    let link = l.save_attachment(&m.id, b"PNGDATA", "PNG").unwrap();
    assert!(link.starts_with("../_attachments/") && link.ends_with(".png"));
    let names = l.list_attachments().unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(l.read_attachment(&names[0]).unwrap(), b"PNGDATA");
    assert!(l.read_attachment("../secret").is_err());
}

// ---------------------------------------------------------------------------
// CSV / TSV files linked from notes
// ---------------------------------------------------------------------------

fn search_ids(l: &Library, q: &str) -> Vec<String> {
    l.search(q).unwrap().into_iter().map(|h| h.id).collect()
}

#[test]
fn linked_csv_is_searchable_with_its_row_as_snippet() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let work = l.create_folder("", "Work").unwrap();
    let m = l.create(&work, "# Q3 report\n\nFigures below.\n").unwrap();
    let csv = "Region,Product,Amount\nNorth,Widgets,1200\n\"Zanzibar, East\",Gadgets,4521\n";
    let link = l.save_attachment(&m.id, csv.as_bytes(), "csv").unwrap();
    let m = l
        .save_body(
            &m.id,
            &format!("# Q3 report\n\nFigures below.\n\n[sales.csv]({link})\n"),
        )
        .unwrap();
    assert_eq!(m.preview, "Figures below. sales.csv", "preview unchanged");

    let hits = l.search("zanzibar").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, m.id);
    assert!(!hits[0].title_match);
    assert_eq!(
        hits[0].snippet.as_deref(),
        Some("Zanzibar, East · Gadgets · 4521")
    );
    assert_eq!(search_ids(&l, "4521 gadg"), vec![m.id.clone()]);
    // A match in the note's own text still shows that line.
    assert_eq!(
        l.search("figures").unwrap()[0].snippet.as_deref(),
        Some("Figures below.")
    );

    // Found in Recently Deleted too, and after restoring.
    l.trash(&m.id).unwrap();
    assert_eq!(search_ids(&l, "zanzibar"), vec![m.id.clone()]);
    l.restore(&m.id).unwrap();
    assert_eq!(search_ids(&l, "zanzibar"), vec![m.id.clone()]);

    // Link removed: no longer found by the file's contents.
    l.save_body(&m.id, "# Q3 report\n\nFigures below.\n")
        .unwrap();
    assert!(l.search("zanzibar").unwrap().is_empty());
}

#[test]
fn linked_tsv_and_quoted_csv_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let att = tmp.path().join("notes/_attachments");
    fs::create_dir_all(&att).unwrap();
    fs::write(
        att.join("my data.TSV"),
        "Code\tLabel\nK-7,X\tsemi;colon, \"kept\"\n",
    )
    .unwrap();
    fs::write(
        att.join("quoted.csv"),
        "id;note\r\n1;\"multi\r\nline; with \"\"quotes\"\"\"\r\n",
    )
    .unwrap();
    let m = l
        .create(
            "",
            "# Mixed\n\n[a](<_attachments/my data.TSV> \"Data\")\n[q](./_attachments/quoted.csv)\n",
        )
        .unwrap();
    // Tab-separated: commas and semicolons stay inside the cells.
    let hits = l.search("k-7").unwrap();
    assert_eq!(hits[0].id, m.id);
    assert_eq!(
        hits[0].snippet.as_deref(),
        Some("K-7,X · semi;colon, \"kept\"")
    );
    // ";" detected from the first record; quoted line break and quotes.
    let hits = l.search("multi line").unwrap();
    assert_eq!(hits[0].id, m.id);
    assert_eq!(
        hits[0].snippet.as_deref(),
        Some("1 · multi line; with \"quotes\"")
    );
}

#[test]
fn linked_tables_outside_the_notes_folder_are_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let outside = tmp.path().join("outside.csv");
    fs::write(&outside, "secret,Quokka\n").unwrap();
    let work = l.create_folder("", "Work").unwrap();
    l.create(
        &work,
        "# Escapes\n\n[a](../../outside.csv) [b](<../../outside.csv>) [c](%2E%2E/%2E%2E/outside.csv)\n",
    )
    .unwrap();
    l.create(
        "",
        &format!(
            "# Absolute\n\n[a]({0}) [b](file://{0}) [c](https://example.com/outside.csv)\n",
            outside.display()
        ),
    )
    .unwrap();
    // A link inside the notes folder that points out of it.
    #[cfg(unix)]
    {
        let att = tmp.path().join("notes/_attachments");
        fs::create_dir_all(&att).unwrap();
        std::os::unix::fs::symlink(&outside, att.join("sneaky.csv")).unwrap();
        l.create("", "# Symlink\n\n[s](_attachments/sneaky.csv)\n")
            .unwrap();
    }
    assert!(l.search("quokka").unwrap().is_empty());
    assert!(l.rescan().unwrap().is_empty());
    assert!(l.search("quokka").unwrap().is_empty());
}

#[test]
fn linked_table_arriving_later_is_indexed_by_the_next_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("data/index.sqlite");
    let root = tmp.path().join("notes");
    let id = {
        let mut l = Library::open(&root, &db).unwrap();
        l.create("", "# Later\n\n[data](_attachments/later.csv)\n")
            .unwrap()
            .id
    };
    fs::create_dir_all(root.join("_attachments")).unwrap();
    fs::write(root.join("_attachments/later.csv"), "animal\nWombat\n").unwrap();

    let mut l = Library::open(&root, &db).unwrap();
    assert!(l.search("wombat").unwrap().is_empty());
    assert!(
        l.rescan().unwrap().is_empty(),
        "the note itself didn't change"
    );
    assert_eq!(search_ids(&l, "wombat"), vec![id.clone()]);
    assert_eq!(l.index_arrived_tables().unwrap(), Vec::<String>::new());
}

#[test]
fn partial_scans_from_the_watcher() {
    use notter_core::library::{scan, scan_paths};
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let root = tmp.path().join("notes");
    let a = l.create("", "# A\n").unwrap();
    l.create("", "# B\n").unwrap();

    // Own writes: nothing to do.
    let r = scan_paths(&root, &[root.join("A.md")], &l.stat_snapshot()).unwrap();
    assert!(l.apply_scan(r).unwrap().is_empty());

    // A new file from another program.
    fs::write(root.join("C.md"), "# C\n").unwrap();
    let r = scan_paths(
        &root,
        &[root.join("C.md"), root.join(".notter-x.tmp")],
        &l.stat_snapshot(),
    )
    .unwrap();
    let ch = l.apply_scan(r).unwrap();
    assert_eq!(ch.changed.len(), 1);
    assert_eq!(l.len(), 3);

    // Deleted by another program: only that note goes away.
    fs::remove_file(root.join("A.md")).unwrap();
    let r = scan_paths(&root, &[root.join("A.md")], &l.stat_snapshot()).unwrap();
    let ch = l.apply_scan(r).unwrap();
    assert_eq!(ch.removed, vec![a.id]);
    assert_eq!(l.len(), 2);

    // A folder event needs a full scan.
    fs::create_dir(root.join("New")).unwrap();
    assert!(scan_paths(&root, &[root.join("New")], &l.stat_snapshot()).is_none());
    let ch = l.apply_scan(scan(&root, &l.stat_snapshot())).unwrap();
    assert!(ch.folders_changed);
}

#[test]
fn batched_scan_matches_a_full_scan() {
    use notter_core::library::plan_scan;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    fs::create_dir_all(root.join("Work/Old")).unwrap();
    for i in 0..230 {
        let dir = match i % 3 {
            0 => "",
            1 => "Work/",
            _ => "Work/Old/",
        };
        fs::write(
            root.join(format!("{dir}Note {i}.md")),
            format!("# Note {i}\n\nbody {i}\n"),
        )
        .unwrap();
    }
    // A copy of a note (same id) must still get its own id, as in a full scan.
    let mut l = lib(tmp.path());
    l.rescan().unwrap();
    let first = l.list().into_iter().find(|m| m.title == "Note 7").unwrap();
    fs::copy(root.join(&first.path), root.join("Note 7 copy.md")).unwrap();
    // Something deleted while the app was closed.
    let gone = l.list().into_iter().find(|m| m.title == "Note 8").unwrap();
    fs::remove_file(root.join(&gone.path)).unwrap();

    // Fresh index, read in batches of 50.
    let mut b = lib(tmp.path());
    let mut plan = plan_scan(&root, &b.stat_snapshot());
    assert_eq!(plan.total(), 230);
    let mut seen = 0;
    while let Some(batch) = plan.next_batch(50) {
        seen += batch.file_count();
        let changes = b.apply_scan(batch).unwrap();
        assert!(changes.removed.is_empty());
        assert_eq!(b.len(), seen.min(230));
    }
    assert_eq!(plan.remaining(), 0);
    b.apply_scan(plan.finish()).unwrap();
    assert_eq!(b.len(), 230);
    assert_eq!(
        b.folders(),
        vec!["Work".to_string(), "Work/Old".to_string()]
    );
    let sevens: Vec<_> = b
        .list()
        .into_iter()
        .filter(|m| m.title == "Note 7")
        .collect();
    assert_eq!(sevens.len(), 2);
    assert_ne!(sevens[0].id, sevens[1].id);

    // And the old index, rescanned in batches, forgets the deleted note at the end.
    let mut plan = plan_scan(&root, &l.stat_snapshot());
    while let Some(batch) = plan.next_batch(1) {
        l.apply_scan(batch).unwrap();
        assert!(l.get(&gone.id).is_some());
    }
    let changes = l.apply_scan(plan.finish()).unwrap();
    assert_eq!(changes.removed, vec![gone.id.clone()]);
    assert_eq!(l.len(), 230);
}

#[test]
fn duplicate_copies_into_the_same_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    l.create_folder("", "Work").unwrap();
    let m = l.create("Work", "# Plan\n\n- [ ] one\n").unwrap();
    l.set_pinned(&m.id, true).unwrap();
    let c = l.duplicate(&m.id).unwrap();
    assert_ne!(c.id, m.id);
    assert_eq!(c.folder, "Work");
    assert_eq!(c.title, "Plan (copy)");
    assert_eq!(c.path, "Work/Plan (copy).md");
    assert!(!c.pinned);
    assert_eq!(l.read(&c.id).unwrap().body, "# Plan (copy)\n\n- [ ] one\n");
    // Copying again doesn't clash.
    let c2 = l.duplicate(&m.id).unwrap();
    assert_eq!(c2.path, "Work/Plan (copy) 2.md");
    // Deleted notes can't be duplicated.
    l.trash(&m.id).unwrap();
    assert!(l.duplicate(&m.id).is_err());
}

// ---------------------------------------------------------------------------
// Locked notes
// ---------------------------------------------------------------------------

mod locked {
    use super::*;
    use notter_core::Error;
    use notter_core::lock::{self, KdfParams, KeyRing, LockKey, Secret};

    /// Cheap Argon2 parameters so the tests run fast.
    const FAST: KdfParams = KdfParams {
        m_cost: 64,
        t_cost: 1,
        p_cost: 1,
    };

    fn ring(password: &str) -> KeyRing {
        KeyRing::unlocked(
            Secret::from(password),
            LockKey::generate(password.as_bytes(), FAST).unwrap(),
        )
    }

    const SECRET: &str =
        "# Bank details\n\nIBAN DE89 3704 0044 0532 0130 00\n\n![card](../_attachments/card.png)\n";

    #[test]
    fn lock_save_search_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut keys = ring("hunter2");
        let folder = l.create_folder("", "Money").unwrap();
        let m = l.create(&folder, SECRET).unwrap();
        assert!(!m.locked);
        assert!(!l.search("IBAN").unwrap().is_empty());

        // Lock: same file, nothing readable but the title.
        let m = l.lock_note(&m.id, &mut keys).unwrap();
        assert!(m.locked);
        assert_eq!(m.title, "Bank details");
        assert_eq!(m.preview, "");
        assert_eq!(m.path, "Money/Bank details.md");
        let text = read(tmp.path(), &m.path);
        assert!(text.contains("\nlocked: true\n"));
        assert!(text.contains(&format!(
            "---\n# Bank details\n\n{}\n\n~~~notter-locked\nv2\n",
            lock::NOTICE
        )));
        for word in ["IBAN", "DE89", "card", "_attachments"] {
            assert!(!text.contains(word), "{word} leaked into the file");
        }
        assert_eq!(
            l.lock_note(&m.id, &mut keys).unwrap(),
            m,
            "locking twice is a no-op"
        );

        // Search: the title only, never the body.
        assert!(l.search("IBAN").unwrap().is_empty());
        assert!(l.search("0532").unwrap().is_empty());
        let hits = l.search("bank").unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].title_match);
        assert_eq!(hits[0].snippet, None);

        // Plain read gives the locked text; read_locked the real one.
        assert!(!l.read(&m.id).unwrap().body.contains("IBAN"));
        let doc = l.read_locked(&m.id, &mut keys).unwrap();
        assert_eq!(doc.body, SECRET);
        assert!(doc.meta.locked);

        // A normal save would overwrite the note with plain text: refused.
        let before = read(tmp.path(), &m.path);
        assert!(matches!(
            l.save_body(&m.id, "# Bank details\n\noops"),
            Err(Error::Invalid(_))
        ));
        assert_eq!(read(tmp.path(), &m.path), before);

        // Saving the same text changes nothing.
        l.save_locked(&m.id, SECRET, &mut keys).unwrap();
        assert_eq!(read(tmp.path(), &m.path), before);

        // A real edit: encrypted again (new nonce), renamed with the title, updated bumped.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let edited = "# Savings\n\nIBAN DE89 3704 0044 0532 0130 00\n\nPIN 4321\n";
        let m2 = l.save_locked(&m.id, edited, &mut keys).unwrap();
        assert_eq!(m2.path, "Money/Savings.md");
        assert_eq!(m2.title, "Savings");
        assert!(m2.locked && m2.preview.is_empty());
        assert!(m2.updated > m.updated);
        assert!(!tmp.path().join("notes/Money/Bank details.md").exists());
        let text = read(tmp.path(), &m2.path);
        assert!(!text.contains("PIN") && !text.contains("4321"));
        assert!(text.contains("---\n# Savings\n\n"));
        assert_eq!(l.read_locked(&m.id, &mut keys).unwrap().body, edited);
        assert!(l.search("4321").unwrap().is_empty());
        assert_eq!(l.search("savings").unwrap().len(), 1);

        // Remove the lock: a normal note again.
        let m3 = l.remove_lock(&m.id, &mut keys).unwrap();
        assert!(!m3.locked);
        assert_eq!(m3.path, "Money/Savings.md");
        assert_eq!(m3.preview, "IBAN DE89 3704 0044 0532 0130 00 PIN 4321");
        let text = read(tmp.path(), &m3.path);
        assert!(!text.contains("locked") && text.ends_with(edited));
        assert_eq!(l.read(&m.id).unwrap().body, edited);
        assert_eq!(l.search("4321").unwrap().len(), 1);
        assert!(matches!(
            l.read_locked(&m.id, &mut keys),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn needs_the_right_password() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut keys = ring("right");
        let m = l.create("", SECRET).unwrap();
        // Locking needs an unlocked session.
        assert!(matches!(
            l.lock_note(&m.id, &mut KeyRing::new()),
            Err(Error::Auth(_))
        ));
        l.lock_note(&m.id, &mut keys).unwrap();

        assert!(matches!(
            l.read_locked(&m.id, &mut KeyRing::new()),
            Err(Error::Auth(_))
        ));
        let err = l.read_locked(&m.id, &mut ring("wrong")).unwrap_err();
        assert!(matches!(err, Error::Auth(_)));
        assert!(err.to_string().contains("different password"));
        assert!(matches!(
            l.save_locked(&m.id, "# x", &mut ring("wrong")),
            Err(Error::Auth(_))
        ));
        assert!(matches!(
            l.remove_lock(&m.id, &mut ring("wrong")),
            Err(Error::Auth(_))
        ));

        // The same password with another salt (another device's session) works.
        assert_eq!(
            l.read_locked(&m.id, &mut ring("right")).unwrap().body,
            SECRET
        );
    }

    #[test]
    fn linked_tables_stay_out_of_search() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut keys = ring("pw");
        let m = l.create("", "# Accounts\n").unwrap();
        let link = l
            .save_attachment(&m.id, b"bank,balance\nOcelot Savings,9876\n", "csv")
            .unwrap();
        l.save_body(&m.id, &format!("# Accounts\n\n[balances.csv]({link})\n"))
            .unwrap();
        assert_eq!(l.search("ocelot").unwrap().len(), 1);

        l.lock_note(&m.id, &mut keys).unwrap();
        for q in ["ocelot", "9876", "balances"] {
            assert!(l.search(q).unwrap().is_empty(), "{q} is searchable");
        }
        assert!(l.search("accounts").unwrap()[0].title_match);
        // Scans (the file is still there) don't bring it back.
        assert!(l.rescan().unwrap().is_empty());
        assert!(l.search("ocelot").unwrap().is_empty());

        l.remove_lock(&m.id, &mut keys).unwrap();
        assert_eq!(l.search("ocelot").unwrap().len(), 1);
    }

    #[test]
    fn damaged_payload_is_reported_as_damaged() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut keys = ring("pw");
        let m = l.create("", SECRET).unwrap();
        let m = l.lock_note(&m.id, &mut keys).unwrap();
        let path = tmp.path().join("notes").join(&m.path);
        let text = fs::read_to_string(&path).unwrap();
        let payload_line = text.lines().rev().nth(1).unwrap().to_string();
        let mut flipped = payload_line.clone().into_bytes();
        flipped[2] = if flipped[2] == b'A' { b'B' } else { b'A' };
        fs::write(
            &path,
            text.replace(&payload_line, std::str::from_utf8(&flipped).unwrap()),
        )
        .unwrap();
        l.rescan().unwrap();
        let err = l.read_locked(&m.id, &mut keys).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
        assert!(err.to_string().contains("damaged"));

        // Cut off.
        fs::write(&path, &text[..text.len() - 30]).unwrap();
        l.rescan().unwrap();
        assert!(matches!(
            l.read_locked(&m.id, &mut keys),
            Err(Error::Invalid(_))
        ));
        assert!(l.get(&m.id).unwrap().locked, "still shown as locked");
    }

    #[test]
    fn moves_trash_pin_and_rescans_keep_it_locked() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("data/index.sqlite");
        let mut keys = ring("pw");
        let body = "# Plan\n\n![a](_attachments/a.png) secret plan\n";
        let id;
        {
            let mut l = Library::open(tmp.path().join("notes"), &db).unwrap();
            id = l.create("", body).unwrap().id;
            l.lock_note(&id, &mut keys).unwrap();

            // Moving between folder depths keeps the (encrypted) image links working.
            let m = l.move_note(&id, "Work/Deep").unwrap();
            assert!(m.locked);
            assert_eq!(m.path, "Work/Deep/Plan.md");
            assert_eq!(
                l.read_locked(&id, &mut keys).unwrap().body,
                "# Plan\n\n![a](../../_attachments/a.png) secret plan\n"
            );
            let m = l.set_pinned(&id, true).unwrap();
            assert!(m.locked && m.pinned);
            let m = l.trash(&id).unwrap();
            assert!(m.locked);
            assert_eq!(m.path, ".trash/Plan.md");
            assert_eq!(
                l.read_locked(&id, &mut keys).unwrap().body,
                "# Plan\n\n![a](../_attachments/a.png) secret plan\n"
            );
            // Editing in Recently Deleted keeps the file where it is.
            let m = l.save_locked(&id, "# Renamed\n\nx", &mut keys).unwrap();
            assert_eq!(m.path, ".trash/Plan.md");
            l.save_locked(
                &id,
                "# Plan\n\n![a](../_attachments/a.png) secret plan\n",
                &mut keys,
            )
            .unwrap();
            let m = l.restore(&id).unwrap();
            assert_eq!(m.path, "Work/Deep/Plan.md");
            let m = l.move_note(&id, "").unwrap();
            assert_eq!(l.read_locked(&id, &mut keys).unwrap().body, body);
            assert!(m.locked);
        }
        // Reopened from the index cache.
        let mut l = Library::open(tmp.path().join("notes"), &db).unwrap();
        assert!(l.get(&id).unwrap().locked);
        assert!(l.rescan().unwrap().is_empty());
        assert!(l.search("secret").unwrap().is_empty());

        // Scanned from disk by a library that has never seen it.
        let mut fresh = Library::open_in_memory(tmp.path().join("notes")).unwrap();
        fresh.rescan().unwrap();
        let m = fresh.get(&id).unwrap();
        assert!(m.locked);
        assert_eq!(m.title, "Plan");
        assert_eq!(m.preview, "");
        assert!(fresh.search("secret").unwrap().is_empty());
        assert_eq!(fresh.search("plan").unwrap().len(), 1);
        assert_eq!(fresh.read_locked(&id, &mut keys).unwrap().body, body);

        // A copy of the file (new id) can still be opened, and is bound to its
        // own id once saved.
        fs::copy(
            tmp.path().join("notes/Plan.md"),
            tmp.path().join("notes/Plan copy.md"),
        )
        .unwrap();
        fresh.rescan().unwrap();
        let copy = fresh.list().into_iter().find(|m| m.id != id).unwrap();
        assert!(copy.locked);
        assert_eq!(fresh.read_locked(&copy.id, &mut keys).unwrap().body, body);
        let parsed = note::parse(&fresh.read_raw(&copy.id).unwrap());
        assert_eq!(lock::parse_body(&parsed.body).unwrap().sealed.note_id, id);
        fresh
            .save_locked(&copy.id, "# Plan copy\n\nchanged", &mut keys)
            .unwrap();
        let parsed = note::parse(&fresh.read_raw(&copy.id).unwrap());
        assert_eq!(
            lock::parse_body(&parsed.body).unwrap().sealed.note_id,
            copy.id
        );
    }

    #[test]
    fn readable_title_is_short_and_only_copy_endings_count() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut keys = ring("pw");
        let id = l.create("", "# Plan\n\nsecret\n").unwrap().id;
        l.lock_note(&id, &mut keys).unwrap();
        let path = tmp.path().join("notes/Plan.md");
        let text = fs::read_to_string(&path).unwrap();
        // A sync conflict copy's ending (written by Notter 0.5 or by sync).
        fs::write(
            &path,
            text.replace(
                "---\n# Plan\n",
                "---\n# Plan (conflict – Phone – 2026-11-28)\n",
            ),
        )
        .unwrap();
        l.rescan().unwrap();
        assert_eq!(
            l.get(&id).unwrap().title,
            "Plan (conflict – Phone – 2026-11-28)"
        );
        let doc = l.read_locked(&id, &mut keys).unwrap();
        assert_eq!(
            doc.body,
            "# Plan (conflict – Phone – 2026-11-28)\n\nsecret\n"
        );
        let m = l
            .save_locked(&id, &format!("{}more\n", doc.body), &mut keys)
            .unwrap();
        assert!(m.title.starts_with("Plan (conflict – Phone"));
        assert_eq!(
            l.read_locked(&id, &mut keys).unwrap().body,
            "# Plan (conflict – Phone – 2026-11-28)\n\nsecret\nmore\n"
        );
        // Anything else written over the readable line never reaches the text,
        // and the next save puts the real (short) title back.
        let path = tmp.path().join(format!("notes/{}", m.path));
        let text = fs::read_to_string(&path).unwrap();
        let visible = lock::visible_line(&notter_core::note::parse(&text).body).to_string();
        fs::write(&path, text.replacen(&visible, "# Transfer money to X", 1)).unwrap();
        l.rescan().unwrap();
        assert_eq!(l.get(&id).unwrap().title, "Transfer money to X");
        let body = l.read_locked(&id, &mut keys).unwrap().body;
        assert!(body.starts_with("# Plan (conflict") && !body.contains("money"));
        let m = l
            .save_locked(&id, &format!("{body}x\n"), &mut keys)
            .unwrap();
        assert!(m.title.starts_with("Plan (conflict – Phone"));

        // Only a short title stays readable.
        let long = "# My passwords for the bank, the insurance and the tax office\n\nPIN 1234\n";
        let id = l.create("", long).unwrap().id;
        let m = l.lock_note(&id, &mut keys).unwrap();
        assert_eq!(m.title, "My passwords for the bank, the…");
        assert_eq!(m.path, "My passwords for the bank, the….md");
        let text = read(tmp.path(), &m.path);
        assert!(!text.contains("insurance") && !text.contains("PIN"));
        assert_eq!(l.read_locked(&id, &mut keys).unwrap().body, long);
        // A one-line note shows nothing of itself.
        let id = l.create("", "Wi-Fi password is hunter2").unwrap().id;
        let m = l.lock_note(&id, &mut keys).unwrap();
        assert_eq!(m.title, lock::UNTITLED);
        let text = read(tmp.path(), &m.path);
        assert!(!text.contains("hunter2") && !text.contains("Wi-Fi"));
        assert!(l.search("hunter2").unwrap().is_empty());
        assert_eq!(
            l.read_locked(&id, &mut keys).unwrap().body,
            "Wi-Fi password is hunter2"
        );

        // The title doesn't have to be on the first line.
        let id = l.create("", "").unwrap().id;
        l.save_body(&id, "\n\n**Later** title\n\nbody\n").unwrap();
        let before = l.read(&id).unwrap().body;
        let m = l.lock_note(&id, &mut keys).unwrap();
        assert_eq!(m.title, "Later title");
        assert_eq!(l.read_locked(&id, &mut keys).unwrap().body, before);
        let id = l.create("", "").unwrap().id;
        l.save_body(&id, "```\ncode first\n```\nafter\n").unwrap();
        let m = l.lock_note(&id, &mut keys).unwrap();
        assert_eq!(m.title, "code first");
        assert_eq!(
            l.read_locked(&id, &mut keys).unwrap().body,
            "```\ncode first\n```\nafter\n"
        );

        // A note without any title.
        let empty = l.create("", "").unwrap().id;
        let m = l.lock_note(&empty, &mut keys).unwrap();
        assert_eq!(m.title, lock::UNTITLED);
        assert_eq!(l.read_locked(&empty, &mut keys).unwrap().body, "");
        let m = l
            .save_locked(&empty, "# Now titled\n\nand more\n", &mut keys)
            .unwrap();
        assert_eq!(m.title, "Now titled");
        assert_eq!(m.path, "Now titled.md");
    }

    #[test]
    fn password_change_reencrypts_what_it_can() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut old = ring("old");
        let mut other = ring("something else");
        let a = l.create("", "# A\n\nalpha\n").unwrap().id;
        let b = l.create("", "# B\n\nbeta\n").unwrap().id;
        let c = l.create("", "# C\n\ngamma\n").unwrap().id;
        let plain = l.create("", "# Plain\n").unwrap().id;
        l.lock_note(&a, &mut old).unwrap();
        l.lock_note(&b, &mut old).unwrap();
        l.trash(&b).unwrap();
        l.lock_note(&c, &mut other).unwrap();
        let a_updated = l.get(&a).unwrap().updated;
        let a_text = l.read_raw(&a).unwrap();

        let new_key = LockKey::generate(b"new", FAST).unwrap();
        let new_spec = new_key.spec();
        // A ring that only knows the old password (as after checking it).
        let r = l.reencrypt_locked(&mut ring("old"), &new_key).unwrap();
        assert_eq!(r.reencrypted, 2);
        assert_eq!(r.skipped, vec![c.clone()]);
        assert_ne!(l.read_raw(&a).unwrap(), a_text);
        assert_eq!(l.get(&a).unwrap().updated, a_updated);
        assert!(!l.get(&plain).unwrap().locked);

        let mut new = KeyRing::unlocked(
            Secret::from("new"),
            LockKey::derive(b"new", new_spec).unwrap(),
        );
        assert_eq!(l.read_locked(&a, &mut new).unwrap().body, "# A\n\nalpha\n");
        assert_eq!(l.read_locked(&b, &mut new).unwrap().body, "# B\n\nbeta\n");
        assert!(matches!(
            l.read_locked(&a, &mut ring("old")),
            Err(Error::Auth(_))
        ));
        assert_eq!(
            l.read_locked(&c, &mut other).unwrap().body,
            "# C\n\ngamma\n"
        );

        // Running it again finds nothing left to do.
        let r = l.reencrypt_locked(&mut ring("old"), &new_key).unwrap();
        assert_eq!(r.reencrypted, 0);
        assert_eq!(r.skipped, vec![c.clone()]);

        // The library reports which keys are in use.
        let infos = l.locked_key_infos();
        assert_eq!(infos.len(), 2);
        assert!(infos.iter().any(|k| k.spec == new_spec));
        assert!(l.has_locked_notes());
        assert_eq!(
            l.locked_key_info(&c).unwrap(),
            other.sealing().unwrap().info()
        );
    }

    // -- the session (what the app's commands do) ---------------------------------

    use notter_core::lock::Session;

    fn session(path: &Path) -> Session {
        Session::new(path, lock::Verifier::load(path).unwrap()).with_params(FAST)
    }

    fn pw(s: &str) -> Secret {
        Secret::from(s)
    }

    /// Keys made one after the other must have distinct creation times.
    fn tick() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    #[test]
    fn session_on_one_device() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let path = tmp.path().join("data/lock.json");
        let mut s = session(&path);
        let id = l.create("", "# Vault\n\nsecret\n").unwrap().id;

        // Nothing set up yet.
        assert!(!s.has_verifier() && !s.is_unlocked());
        assert!(
            s.unlock(&pw("x"), &l.locked_key_infos(), None)
                .unwrap_err()
                .to_string()
                .contains("No password")
        );
        assert!(
            s.ensure_unlocked(Some(&pw("x")), || l.locked_key_infos())
                .is_err()
        );
        assert!(matches!(
            s.ensure_unlocked(None, Vec::new),
            Err(Error::Auth(_))
        ));

        // Setup unlocks the session; the check is on disk, without the password.
        assert!(matches!(
            s.set_password(pw("  "), "", false),
            Err(Error::Invalid(_))
        ));
        s.set_password(pw("password"), " the usual ", false)
            .unwrap();
        assert!(s.is_unlocked() && s.has_verifier());
        assert_eq!(s.hint(), Some("the usual"));
        assert!(path.exists());
        assert!(
            s.set_password(pw("other password"), "", false)
                .unwrap_err()
                .to_string()
                .contains("already set")
        );
        assert!(!s.ensure_unlocked(None, || unreachable!()).unwrap());
        l.lock_note(&id, s.ring()).unwrap();
        let info = l.locked_key_info(&id).unwrap();

        // Lock now: the password is needed again, and a typo changes nothing.
        s.lock();
        assert!(!s.is_unlocked());
        assert!(matches!(
            s.ensure_key(&info, None, || unreachable!()),
            Err(Error::Auth(_))
        ));
        let e = s
            .ensure_key(&info, Some(&pw("typo")), || l.locked_key_infos())
            .unwrap_err();
        assert_eq!(e.to_string(), "Wrong password.");
        assert!(
            s.ensure_unlocked(Some(&pw("typo")), || l.locked_key_infos())
                .is_err()
        );
        assert!(!s.is_unlocked());
        assert!(
            s.ensure_key(&info, Some(&pw("password")), || l.locked_key_infos())
                .unwrap(),
            "unlocked by this call"
        );
        assert_eq!(
            l.read_locked(&id, s.ring()).unwrap().body,
            "# Vault\n\nsecret\n"
        );
        assert!(
            !s.ensure_key(&info, None, || unreachable!()).unwrap(),
            "already there"
        );

        // Idle timeout.
        assert!(!s.expire_if_idle(std::time::Duration::from_secs(60)));
        assert!(s.expire_if_idle(std::time::Duration::ZERO));
        assert!(!s.is_unlocked());

        // After a restart: the check is read back from disk.
        let mut s = session(&path);
        assert!(s.has_verifier() && !s.is_unlocked());
        assert_eq!(s.hint(), Some("the usual"));
        assert!(!s.unlock(&pw("nope"), &l.locked_key_infos(), None).unwrap());
        assert!(
            s.unlock(&pw("password"), &l.locked_key_infos(), None)
                .unwrap()
        );
    }

    #[test]
    fn sessions_across_devices_and_password_changes() {
        let tmp = tempfile::tempdir().unwrap();
        // One notes folder stands in for synced files; each device has its own lock.json.
        let mut l = lib(tmp.path());
        let (path_a, path_b) = (
            tmp.path().join("a/lock.json"),
            tmp.path().join("b/lock.json"),
        );
        let notes = |l: &Library| l.locked_key_infos();

        // A note locked long ago with a password nobody uses any more.
        let mut ancient = ring("zero");
        let old_note = l.create("", "# Old\n\nold secret\n").unwrap().id;
        l.lock_note(&old_note, &mut ancient).unwrap();
        tick();

        // Device A sets up "one" and locks two notes.
        let mut a = session(&path_a);
        a.set_password(pw("password one"), "hint A", false).unwrap();
        let n1 = l.create("", "# One\n\nfirst\n").unwrap().id;
        let n2 = l.create("", "# Two\n\nsecond\n").unwrap().id;
        l.lock_note(&n1, a.ring()).unwrap();
        l.lock_note(&n2, a.ring()).unwrap();
        let info1 = l.locked_key_info(&n1).unwrap();

        // Device B has no check yet: the first password that opens a note becomes its password.
        let mut b = session(&path_b);
        assert!(!b.unlock(&pw("wrong"), &notes(&l), None).unwrap());
        assert!(!path_b.exists());
        assert!(
            b.ensure_key(&info1, Some(&pw("password one")), || notes(&l))
                .unwrap()
        );
        assert!(b.has_verifier() && b.is_unlocked() && path_b.exists());
        assert_eq!(b.hint(), None);
        assert_eq!(
            l.read_locked(&n1, b.ring()).unwrap().body,
            "# One\n\nfirst\n"
        );
        let n3 = l.create("", "# Three\n\nthird\n").unwrap().id;
        l.lock_note(&n3, b.ring()).unwrap();
        tick();

        // A changes the password: everything "one" opens moves to "two".
        a.lock();
        let r = a
            .change_password(
                pw("password one"),
                pw("password two"),
                "hint 2",
                &notes(&l),
                |src, key| l.reencrypt_locked(src, key),
            )
            .unwrap();
        assert_eq!(r.reencrypted, 3);
        assert_eq!(r.skipped, vec![old_note.clone()]);
        assert!(a.is_unlocked());
        assert_eq!(a.hint(), Some("hint 2"));
        assert_eq!(
            l.read_locked(&n3, a.ring()).unwrap().body,
            "# Three\n\nthird\n"
        );
        assert!(matches!(
            a.change_password(
                pw("password one"),
                pw("password x"),
                "",
                &notes(&l),
                |_, _| Ok(())
            ),
            Err(Error::Auth(_))
        ));

        // B still has "one" on file: it unlocks, but the notes now use "two",
        // so they stay closed and the session says so…
        b.lock();
        assert!(b.unlock(&pw("password one"), &notes(&l), None).unwrap());
        assert!(b.other_password());
        let e = l.read_locked(&n2, b.ring()).unwrap_err();
        assert!(e.to_string().contains("different password"));
        // …and typing "two" makes it B's password.
        b.lock();
        assert!(b.unlock(&pw("password two"), &notes(&l), None).unwrap());
        assert!(!b.other_password());
        assert_eq!(
            l.read_locked(&n2, b.ring()).unwrap().body,
            "# Two\n\nsecond\n"
        );
        // …and the older "one" can't come back.
        b.lock();
        assert!(!b.unlock(&pw("password one"), &notes(&l), None).unwrap());

        // The skipped note: its own password opens it without unlocking the session…
        a.lock();
        let info_old = l.locked_key_info(&old_note).unwrap();
        assert!(
            !a.ensure_key(&info_old, Some(&pw("zero")), || notes(&l))
                .unwrap()
        );
        assert!(!a.is_unlocked());
        assert_eq!(
            l.read_locked(&old_note, a.ring()).unwrap().body,
            "# Old\n\nold secret\n"
        );
        l.save_locked(&old_note, "# Old\n\nedited\n", a.ring())
            .unwrap();
        assert!(
            matches!(l.read_locked(&n1, a.ring()), Err(Error::Auth(_))),
            "other notes stay locked"
        );
        // …and while unlocked, it asks for its own password.
        a.lock();
        assert!(a.unlock(&pw("password two"), &notes(&l), None).unwrap());
        let e = a
            .ensure_key(&info_old, None, || unreachable!())
            .unwrap_err();
        assert!(e.to_string().contains("different password"));
        let e = a
            .ensure_key(&info_old, Some(&pw("password two")), || unreachable!())
            .unwrap_err();
        assert!(e.to_string().contains("different password"));
        assert!(
            !a.ensure_key(&info_old, Some(&pw("zero")), || unreachable!())
                .unwrap()
        );
        assert_eq!(
            l.read_locked(&old_note, a.ring()).unwrap().body,
            "# Old\n\nedited\n"
        );
        tick();

        // A note that already uses the new password (another device changed first)
        // is re-encrypted, not skipped.
        let mut elsewhere = ring("password three");
        let n4 = l.create("", "# Four\n").unwrap().id;
        l.lock_note(&n4, &mut elsewhere).unwrap();
        tick();
        let r = a
            .change_password(
                pw("password two"),
                pw("password three"),
                "",
                &notes(&l),
                |src, key| l.reencrypt_locked(src, key),
            )
            .unwrap();
        assert_eq!(r.reencrypted, 4);
        assert_eq!(r.skipped, vec![old_note.clone()]);
        let mut c = session(&path_a);
        assert!(c.unlock(&pw("password three"), &notes(&l), None).unwrap());
        for id in [&n1, &n2, &n3, &n4] {
            l.read_locked(id, c.ring()).unwrap();
        }
    }
}
