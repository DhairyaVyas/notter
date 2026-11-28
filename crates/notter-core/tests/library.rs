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
        fs::write(root.join(format!("{dir}Note {i}.md")), format!("# Note {i}\n\nbody {i}\n")).unwrap();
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
    assert_eq!(b.folders(), vec!["Work".to_string(), "Work/Old".to_string()]);
    let sevens: Vec<_> = b.list().into_iter().filter(|m| m.title == "Note 7").collect();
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
