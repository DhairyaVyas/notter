//! Note links and #tags through the library: the index stays right after
//! saves, renames, moves, trash, restore, purge, external edits and locking.

use std::fs;
use std::path::Path;

use notter_core::links::{Backlink, OutgoingLink, TagCount};
use notter_core::{Library, note};

fn lib(dir: &Path) -> Library {
    Library::open_in_memory(dir.join("notes")).unwrap()
}

/// Writes a note file as another program would (fixed id and edit time).
fn write(dir: &Path, rel: &str, id: &str, updated: &str, body: &str) {
    let path = dir.join("notes").join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = format!(
        "---\nid: {id}\ncreated: 2026-01-01T00:00:00Z\nupdated: {updated}\npinned: false\n---\n{body}"
    );
    fs::write(path, text).unwrap();
}

fn tags(l: &Library) -> Vec<(String, usize)> {
    l.tags()
        .unwrap()
        .into_iter()
        .map(|TagCount { tag, count }| (tag, count))
        .collect()
}

fn tag(name: &str, count: usize) -> (String, usize) {
    (name.to_string(), count)
}

fn backlink_ids(l: &Library, id: &str) -> Vec<String> {
    l.backlinks(id).unwrap().into_iter().map(|b| b.id).collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn tags_follow_saves_trash_restore_and_purge() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let a = l
        .create(
            "",
            "# Standup\n\n#work/Meetings #urgent\n\n`#code` is not a tag\n",
        )
        .unwrap();
    let b = l
        .create("Work", "# Plan\n\n#work and #work/meetings and #WORK\n")
        .unwrap();
    let c = l.create("", "# Ideas\n\n#café #work-x\n").unwrap();

    // Nested tags count for their parents, once per note; tree order; the
    // display name is the most used spelling (ties: Unicode order).
    assert_eq!(
        tags(&l),
        vec![
            tag("café", 1),
            tag("urgent", 1),
            tag("work", 2),
            tag("work/Meetings", 2),
            tag("work-x", 1),
        ]
    );
    assert_eq!(
        sorted(l.notes_with_tag("work").unwrap()),
        sorted(vec![a.id.clone(), b.id.clone()])
    );
    assert_eq!(
        sorted(l.notes_with_tag("#WORK/meetings").unwrap()),
        sorted(vec![a.id.clone(), b.id.clone()])
    );
    assert_eq!(l.notes_with_tag("cafe").unwrap(), vec![c.id.clone()]);
    assert_eq!(l.notes_with_tag("Café").unwrap(), vec![c.id.clone()]);
    assert!(l.notes_with_tag("code").unwrap().is_empty());
    assert!(l.notes_with_tag("").unwrap().is_empty());
    assert!(l.notes_with_tag("#").unwrap().is_empty());

    // Editing replaces the note's tags.
    l.save_body(&a.id, "# Standup\n\nno tags now\n").unwrap();
    assert_eq!(
        l.notes_with_tag("work/meetings").unwrap(),
        vec![b.id.clone()]
    );
    assert!(l.notes_with_tag("urgent").unwrap().is_empty());

    // Recently Deleted notes don't count; restoring brings them back.
    l.trash(&b.id).unwrap();
    assert!(l.notes_with_tag("work").unwrap().is_empty());
    assert!(!tags(&l).iter().any(|(t, _)| t == "work"));
    l.restore(&b.id).unwrap();
    assert_eq!(l.notes_with_tag("work").unwrap(), vec![b.id.clone()]);

    // Moving the note or its folder keeps them.
    l.move_note(&c.id, "Work").unwrap();
    l.rename_folder("Work", "Job").unwrap();
    assert_eq!(l.notes_with_tag("work").unwrap(), vec![b.id.clone()]);
    assert_eq!(l.notes_with_tag("cafe").unwrap(), vec![c.id.clone()]);

    // Purged: gone for good.
    l.trash(&c.id).unwrap();
    l.purge(&c.id).unwrap();
    assert!(l.notes_with_tag("cafe").unwrap().is_empty());
    assert_eq!(tags(&l), vec![tag("work", 1), tag("work/meetings", 1)]);
}

#[test]
fn display_name_is_the_most_used_spelling() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    l.create("", "# A\n\n#Travel\n").unwrap();
    l.create("", "# B\n\n#travel\n").unwrap();
    l.create("", "# C\n\n#travel/Japan\n").unwrap();
    assert_eq!(tags(&l), vec![tag("travel", 3), tag("travel/Japan", 1)]);
}

#[test]
fn links_resolve_by_title_and_give_backlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let trip = l.create("Travel", "# Trip to Lisbon\n\npastéis\n").unwrap();
    let cafe = l.create("", "# Café list\n").unwrap();
    let index = l
        .create(
            "",
            "# Index\n\n* See [[trip to  LISBON|the trip]] for details.\n* [[Cafe list]] and [[Nowhere]]\n* [[Trip to Lisbon]] again\n",
        )
        .unwrap();
    let other = l
        .create("Work", "# Other\n\n```\n[[Trip to Lisbon]]\n```\n")
        .unwrap();

    assert_eq!(
        l.resolve_link("Trip to Lisbon").unwrap(),
        Some(trip.id.clone())
    );
    assert_eq!(
        l.resolve_link("  trip TO lisbon ").unwrap(),
        Some(trip.id.clone())
    );
    assert_eq!(l.resolve_link("cafe list").unwrap(), Some(cafe.id.clone()));
    assert_eq!(l.resolve_link("Nowhere").unwrap(), None);
    assert_eq!(l.resolve_link("").unwrap(), None);

    assert_eq!(
        l.backlinks(&trip.id).unwrap(),
        vec![Backlink {
            id: index.id.clone(),
            title: "Index".into(),
            folder: "".into(),
            snippet: "See the trip for details.".into(),
        }]
    );
    assert_eq!(backlink_ids(&l, &cafe.id), vec![index.id.clone()]);
    assert!(l.backlinks(&other.id).unwrap().is_empty());
    assert!(l.backlinks("missing").unwrap().is_empty());

    assert_eq!(
        l.outgoing_links(&index.id).unwrap(),
        vec![
            OutgoingLink {
                target: "trip to LISBON".into(),
                id: Some(trip.id.clone())
            },
            OutgoingLink {
                target: "Cafe list".into(),
                id: Some(cafe.id.clone())
            },
            OutgoingLink {
                target: "Nowhere".into(),
                id: None
            },
        ]
    );

    // A note created with the missing title resolves the link.
    let nowhere = l.create("", "# Nowhere\n").unwrap();
    assert_eq!(
        l.outgoing_links(&index.id).unwrap()[2].id,
        Some(nowhere.id.clone())
    );
    assert_eq!(backlink_ids(&l, &nowhere.id), vec![index.id.clone()]);

    // Renaming the target (its first line) breaks the link until links are renamed.
    l.save_body(&trip.id, "# Lisbon trip\n").unwrap();
    assert!(l.backlinks(&trip.id).unwrap().is_empty());
    assert_eq!(l.resolve_link("Trip to Lisbon").unwrap(), None);

    // A note in Recently Deleted is neither a target nor a source.
    l.trash(&cafe.id).unwrap();
    assert_eq!(l.resolve_link("Café list").unwrap(), None);
    assert!(l.backlinks(&cafe.id).unwrap().is_empty());
    l.trash(&index.id).unwrap();
    assert!(l.backlinks(&nowhere.id).unwrap().is_empty());
    l.restore(&index.id).unwrap();
    assert_eq!(backlink_ids(&l, &nowhere.id), vec![index.id.clone()]);

    // Self-links aren't backlinks.
    let me = l.create("", "# Me\n\n[[Me]]\n").unwrap();
    assert!(l.backlinks(&me.id).unwrap().is_empty());
}

#[test]
fn duplicate_titles_resolve_to_the_most_recent_note() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(
        dir,
        "Plan.md",
        "OLD",
        "2026-01-01T00:00:00Z",
        "# Plan\n\nold\n",
    );
    write(
        dir,
        "Work/Plan.md",
        "NEW",
        "2026-03-01T00:00:00Z",
        "# plan\n\nnew\n",
    );
    write(
        dir,
        "Links.md",
        "LINKS",
        "2026-02-01T00:00:00Z",
        "# Links\n\n[[Plan]]\n",
    );
    let mut l = lib(dir);
    l.rescan().unwrap();
    assert_eq!(l.resolve_link("PLAN").unwrap().as_deref(), Some("NEW"));
    assert_eq!(backlink_ids(&l, "NEW"), vec!["LINKS".to_string()]);
    assert!(l.backlinks("OLD").unwrap().is_empty());
    // Editing the older one makes it the most recent.
    l.save_body("OLD", "# Plan\n\nedited\n").unwrap();
    assert_eq!(l.resolve_link("plan").unwrap().as_deref(), Some("OLD"));
    assert_eq!(backlink_ids(&l, "OLD"), vec!["LINKS".to_string()]);
    assert!(l.backlinks("NEW").unwrap().is_empty());
}

#[test]
fn external_edits_and_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(
        dir,
        "A.md",
        "A",
        "2026-01-01T00:00:00Z",
        "# A\n\n#one [[B]]\n",
    );
    write(dir, "B.md", "B", "2026-01-01T00:00:00Z", "# B\n");
    let index_path = dir.join("index.sqlite");
    {
        let mut l = Library::open(dir.join("notes"), &index_path).unwrap();
        l.rescan().unwrap();
        assert_eq!(tags(&l), vec![tag("one", 1)]);
        assert_eq!(backlink_ids(&l, "B"), vec!["A".to_string()]);
    }
    // Reopened from the index: still there without reading the files.
    let mut l = Library::open(dir.join("notes"), &index_path).unwrap();
    assert_eq!(tags(&l), vec![tag("one", 1)]);
    assert_eq!(backlink_ids(&l, "B"), vec!["A".to_string()]);

    // Changed by another program.
    std::thread::sleep(std::time::Duration::from_millis(20));
    write(dir, "A.md", "A", "2026-01-02T00:00:00Z", "# A\n\n#two\n");
    l.rescan().unwrap();
    assert_eq!(tags(&l), vec![tag("two", 1)]);
    assert!(l.backlinks("B").unwrap().is_empty());

    // Deleted by another program.
    fs::remove_file(dir.join("notes/A.md")).unwrap();
    l.rescan().unwrap();
    assert!(tags(&l).is_empty());
}

#[test]
fn synced_notes_are_indexed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let target = l.create("", "# Target\n").unwrap();
    let text = "---\nid: SYNCED\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-01T00:00:00Z\npinned: false\n---\n# From phone\n\n#mobile [[Target]]\n";
    l.write_raw("From phone.md", text).unwrap();
    assert_eq!(
        l.notes_with_tag("mobile").unwrap(),
        vec!["SYNCED".to_string()]
    );
    assert_eq!(backlink_ids(&l, &target.id), vec!["SYNCED".to_string()]);
}

#[test]
fn rename_links_rewrites_other_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut l = lib(dir);
    let target = l.create("", "# Old name\n\nSee [[Old name]].\n").unwrap();
    let a = l
        .create(
            "",
            "# A\n\n[[Old name]], [[old  NAME|shown]] and `[[Old name]]`.\n\n```\n[[Old name]]\n```\n",
        )
        .unwrap();
    let b = l.create("Work", "# B\n\n| [[Old name\\|x]] |\n").unwrap();
    let c = l.create("", "# C\n\n[[Old name 2]] [[Other]]\n").unwrap();
    let trashed = l.create("", "# Trashed\n\n[[Old name]]\n").unwrap();
    l.trash(&trashed.id).unwrap();
    let c_before = fs::read_to_string(dir.join("notes").join(&c.path)).unwrap();

    // Not yet renamed: the old title still exists, so nothing changes.
    assert!(l.rename_links("Old name", "New name").unwrap().is_empty());

    let renamed = l
        .save_body(&target.id, "# New name\n\nSee [[Old name]].\n")
        .unwrap();
    assert_eq!(renamed.title, "New name");
    // Case-only changes and titles that can't be links change nothing.
    assert!(l.rename_links("Old name", "OLD NAME").unwrap().is_empty());
    assert!(
        l.rename_links("Old name", "Bad ]] title")
            .unwrap()
            .is_empty()
    );
    assert!(l.rename_links("", "New name").unwrap().is_empty());

    let changed = l.rename_links("Old name", "New name").unwrap();
    assert_eq!(
        sorted(changed),
        sorted(vec![target.id.clone(), a.id.clone(), b.id.clone()])
    );
    assert_eq!(
        l.read(&a.id).unwrap().body,
        "# A\n\n[[New name]], [[New name|shown]] and `[[Old name]]`.\n\n```\n[[Old name]]\n```\n"
    );
    assert_eq!(l.read(&b.id).unwrap().body, "# B\n\n| [[New name\\|x]] |\n");
    assert_eq!(
        l.read(&target.id).unwrap().body,
        "# New name\n\nSee [[New name]].\n"
    );
    // Untouched: no matching link, and the note in Recently Deleted.
    assert_eq!(
        fs::read_to_string(dir.join("notes").join(&c.path)).unwrap(),
        c_before
    );
    assert_eq!(
        l.read(&trashed.id).unwrap().body,
        "# Trashed\n\n[[Old name]]\n"
    );

    // The index follows: the backlinks are back.
    assert_eq!(
        sorted(backlink_ids(&l, &target.id)),
        sorted(vec![a.id.clone(), b.id.clone()])
    );
    // Nothing left to do.
    assert!(l.rename_links("Old name", "New name").unwrap().is_empty());

    // Another note still has the old title: links are left alone.
    let other = l.create("", "# Shared\n").unwrap();
    let d = l.create("", "# D\n\n[[Shared]]\n").unwrap();
    l.create("", "# Shared\n\nsecond note with this title\n")
        .unwrap();
    l.save_body(&other.id, "# Renamed shared\n").unwrap();
    assert!(
        l.rename_links("Shared", "Renamed shared")
            .unwrap()
            .is_empty()
    );
    assert_eq!(l.read(&d.id).unwrap().body, "# D\n\n[[Shared]]\n");
}

#[test]
fn front_matter_and_title_line_survive_rename_links() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(dir, "Target.md", "T", "2026-01-01T00:00:00Z", "# Target\n");
    let text = "---\nid: L\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-01T00:00:00Z\npinned: true\ntags: [keep]\n---\n\n[[Target]] notes\n";
    let path = dir.join("notes/Links.md");
    fs::write(&path, text).unwrap();
    let mut l = lib(dir);
    l.rescan().unwrap();
    l.save_body("T", "# Goal\n").unwrap();
    assert_eq!(
        l.rename_links("Target", "Goal").unwrap(),
        vec!["L".to_string()]
    );
    // The link was the note's title line: the note's title and file follow.
    let m = l.get("L").unwrap().clone();
    assert_eq!(m.title, "[[Goal]] notes");
    let parsed = note::parse(&fs::read_to_string(dir.join("notes").join(&m.path)).unwrap());
    assert!(parsed.fm.pinned);
    assert_eq!(parsed.fm.extra, vec!["tags: [keep]"]);
    assert_eq!(parsed.lead, "\n");
    assert_eq!(parsed.body, "[[Goal]] notes\n");
}

mod locked {
    use super::*;
    use notter_core::lock::{KdfParams, KeyRing, LockKey, Secret};

    const FAST: KdfParams = KdfParams {
        m_cost: 64,
        t_cost: 1,
        p_cost: 1,
    };

    #[test]
    fn locked_notes_have_no_tags_or_links_but_can_be_linked_to() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = lib(tmp.path());
        let mut keys =
            KeyRing::unlocked(Secret::from("pw"), LockKey::generate(b"pw", FAST).unwrap());
        let target = l.create("", "# Target\n").unwrap();
        let secret = l
            .create(
                "",
                "# Secret #visible-title-tag\n\n#private [[Target]] [[Old]]\n",
            )
            .unwrap();
        assert_eq!(
            l.notes_with_tag("private").unwrap(),
            vec![secret.id.clone()]
        );
        assert_eq!(backlink_ids(&l, &target.id), vec![secret.id.clone()]);

        l.lock_note(&secret.id, &mut keys).unwrap();
        assert!(tags(&l).is_empty());
        assert!(l.backlinks(&target.id).unwrap().is_empty());
        assert!(l.outgoing_links(&secret.id).unwrap().is_empty());

        // Saving the locked note doesn't index its text either.
        l.save_locked(&secret.id, "# Secret\n\n#private2 [[Target]]\n", &mut keys)
            .unwrap();
        assert!(tags(&l).is_empty());
        assert!(l.backlinks(&target.id).unwrap().is_empty());

        // Its (visible) title is a link target.
        let links = l.create("", "# Links\n\n[[Secret]]\n").unwrap();
        assert_eq!(l.resolve_link("secret").unwrap(), Some(secret.id.clone()));
        assert_eq!(backlink_ids(&l, &secret.id), vec![links.id.clone()]);

        // rename_links never touches a locked note.
        let old = l.create("", "# Old\n").unwrap();
        l.save_body(&old.id, "# New\n").unwrap();
        assert!(l.rename_links("Old", "New").unwrap().is_empty());

        // Unlocked again: indexed again.
        l.remove_lock(&secret.id, &mut keys).unwrap();
        assert_eq!(
            l.notes_with_tag("private2").unwrap(),
            vec![secret.id.clone()]
        );
    }
}
