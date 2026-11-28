//! Version history through the library: what gets saved when, restoring,
//! locked notes, deleted notes, other programs and the AI add-on.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use notter_core::history::{Actor, Reason};
use notter_core::lock::{KdfParams, KeyRing, LockKey, Secret};
use notter_core::{Error, HistoryStore, Library};

const MIN: i64 = 60_000;

struct Clock(Arc<AtomicI64>);

impl Clock {
    fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

/// A library with an in-memory history whose clock the test controls.
fn lib_with_history(dir: &Path) -> (Library, Clock) {
    let mut l = Library::open_in_memory(dir.join("notes")).unwrap();
    let now = Arc::new(AtomicI64::new(notter_core::note::now_ms()));
    let mut h = HistoryStore::open_in_memory().unwrap();
    let c = now.clone();
    h.set_clock(move || c.load(Ordering::SeqCst));
    l.set_history(Some(h));
    (l, Clock(now))
}

fn bodies(l: &Library, id: &str) -> Vec<String> {
    l.versions(id)
        .unwrap()
        .iter()
        .map(|v| l.read_version(id, v.ts).unwrap().body)
        .collect()
}

fn reasons(l: &Library, id: &str) -> Vec<Reason> {
    l.versions(id).unwrap().iter().map(|v| v.reason).collect()
}

#[test]
fn edits_keep_one_version_per_editing_period() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut l, clock) = lib_with_history(tmp.path());
    let id = l.create("", "# Plan\n").unwrap().id;
    // Creating a note saves nothing.
    assert!(l.versions(&id).unwrap().is_empty());

    // Typing for 15 minutes, autosaving every 600 ms.
    let mut body = String::from("# Plan\n");
    for i in 0..1500 {
        body = format!("# Plan\n\nstep {i}\n");
        l.save_body(&id, &body).unwrap();
        clock.advance(600);
    }
    let v = l.versions(&id).unwrap();
    // Before editing + one per 10-minute period (0-10, 10-15); the newest is
    // the current text.
    assert_eq!(v.len(), 3, "{v:#?}");
    assert_eq!(bodies(&l, &id)[0], body);
    assert_eq!(bodies(&l, &id)[2], "# Plan\n");
    assert!(v[0].current);
    assert!(!v[1].current && !v[2].current);
    assert_eq!(v[0].title, "Plan");
    assert!(v.iter().all(|v| v.reason == Reason::Edit && !v.locked));

    // Saving the same text again changes nothing.
    l.save_body(&id, &body).unwrap();
    assert_eq!(l.versions(&id).unwrap().len(), 3);
}

#[test]
fn restore_puts_a_version_back_and_can_be_undone() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut l, clock) = lib_with_history(tmp.path());
    l.create_folder("", "Work").unwrap();
    let id = l
        .create("Work", "# Trip\n\n![map](../_attachments/map.png)\n")
        .unwrap()
        .id;
    l.save_body(&id, "# Trip\n\n![map](../_attachments/map.png)\n\nday 1\n")
        .unwrap();
    clock.advance(20 * MIN);
    l.save_body(&id, "# Holiday\n\nall rewritten\n").unwrap();
    // Moved to the top level since.
    let m = l.move_note(&id, "").unwrap();
    assert_eq!(m.path, "Holiday.md");

    let v = l.versions(&id).unwrap();
    assert_eq!(v.len(), 3);
    let oldest = v[2].ts;
    // Shown with image links that work from where the note is now.
    let doc = l.read_version(&id, oldest).unwrap();
    assert_eq!(doc.body, "# Trip\n\n![map](_attachments/map.png)\n");
    assert_eq!(doc.title, "Trip");
    assert!(!doc.locked);
    assert_eq!(Path::new(&doc.dir), tmp.path().join("notes"));

    clock.advance(MIN);
    let m = l.restore_version(&id, oldest).unwrap();
    assert_eq!(m.id, id);
    assert_eq!(m.folder, "");
    assert_eq!(m.title, "Trip");
    assert_eq!(m.path, "Trip.md");
    assert_eq!(
        l.read(&id).unwrap().body,
        "# Trip\n\n![map](_attachments/map.png)\n"
    );
    // The text from before the restore was already the newest version (the
    // last edit), so no copy was needed.
    let v = l.versions(&id).unwrap();
    assert_eq!(v.len(), 3);
    // (Not marked current: its image link was written for the old folder.)
    assert!(v.iter().all(|v| !v.current));

    // Undo: restore the version from before.
    let m = l.restore_version(&id, v[0].ts).unwrap();
    assert_eq!(m.title, "Holiday");
    assert_eq!(l.read(&id).unwrap().body, "# Holiday\n\nall rewritten\n");
    // The restored text (not in history as its own version) was saved first.
    assert_eq!(reasons(&l, &id)[0], Reason::Restore);
    assert_eq!(
        bodies(&l, &id)[0],
        "# Trip\n\n![map](_attachments/map.png)\n"
    );

    // Unknown versions are a clear error.
    assert!(matches!(
        l.restore_version(&id, 42),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn restoring_after_more_edits_keeps_everything() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut l, clock) = lib_with_history(tmp.path());
    let id = l.create("", "# A\n").unwrap().id;
    l.save_body(&id, "# A\n\none\n").unwrap();
    let first = l.versions(&id).unwrap()[1].ts; // "# A\n"
    clock.advance(MIN);
    // Restoring during an editing period must not overwrite that period's version.
    l.restore_version(&id, first).unwrap();
    let v = l.versions(&id).unwrap();
    assert_eq!(
        v.iter().map(|v| v.current).collect::<Vec<_>>(),
        [false, true]
    );
    clock.advance(MIN);
    l.save_body(&id, "# A\n\ntwo\n").unwrap();
    let all = bodies(&l, &id);
    assert!(all.contains(&"# A\n\none\n".to_string()), "{all:?}");
    assert!(all.contains(&"# A\n\ntwo\n".to_string()));
    assert!(all.contains(&"# A\n".to_string()));
}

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

#[test]
fn locked_notes_stay_encrypted_in_history() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut l, clock) = lib_with_history(tmp.path());
    let mut keys = ring("hunter2");
    let id = l.create("", "# Bank\n\nPIN 1234\n").unwrap().id;
    l.save_body(&id, "# Bank\n\nPIN 4321\n").unwrap();
    assert_eq!(l.versions(&id).unwrap().len(), 2);

    // Locking deletes the readable versions.
    clock.advance(MIN);
    l.lock_note(&id, &mut keys).unwrap();
    assert!(l.versions(&id).unwrap().is_empty());

    // Edits of the locked note are kept, encrypted.
    clock.advance(MIN);
    l.save_locked(&id, "# Bank\n\nPIN 1111\n", &mut keys)
        .unwrap();
    clock.advance(20 * MIN);
    l.save_locked(&id, "# Bank\n\nPIN 2222\n", &mut keys)
        .unwrap();
    let v = l.versions(&id).unwrap();
    assert_eq!(v.len(), 3);
    assert!(v.iter().all(|v| v.locked && v.title == "Bank"));
    let db_text = l.history().unwrap().read(&id, v[1].ts).unwrap();
    for leaked in ["1111", "2222", "4321"] {
        assert!(!db_text.contains(leaked), "{leaked} is readable in history");
    }
    let doc = l.read_version(&id, v[1].ts).unwrap();
    assert!(doc.locked);
    assert!(doc.body.contains("~~~notter-locked"));
    assert!(!doc.body.contains("1111"));
    assert!(l.version_key_info(&id, v[1].ts).is_ok());
    assert_eq!(
        l.read_locked_version(&id, v[1].ts, &mut keys).unwrap().body,
        "# Bank\n\nPIN 1111\n"
    );
    // Wrong password: an error, nothing shown.
    assert!(matches!(
        l.read_locked_version(&id, v[1].ts, &mut ring("nope")),
        Err(Error::Auth(_))
    ));

    // Restoring a locked version keeps the note locked.
    let m = l.restore_version(&id, v[1].ts).unwrap();
    assert!(m.locked);
    assert_eq!(
        l.read_locked(&id, &mut keys).unwrap().body,
        "# Bank\n\nPIN 1111\n"
    );

    // A plain version can't quietly unlock a locked note.
    l.history()
        .unwrap()
        .snapshot(&id, "---\nid: x\n---\n# Bank\n\nplain\n", Reason::External)
        .unwrap();
    let plain = l.versions(&id).unwrap()[0].ts;
    assert!(matches!(
        l.read_locked_version(&id, plain, &mut keys),
        Err(Error::Invalid(_))
    ));
    let err = l.restore_version(&id, plain).unwrap_err();
    assert!(
        err.to_string().contains("Remove the note's lock first"),
        "{err}"
    );

    // And a locked version can't be put into a note that is no longer locked.
    clock.advance(MIN);
    l.remove_lock(&id, &mut keys).unwrap();
    let locked_version = l
        .versions(&id)
        .unwrap()
        .into_iter()
        .find(|v| v.locked)
        .unwrap()
        .ts;
    let err = l.restore_version(&id, locked_version).unwrap_err();
    assert!(err.to_string().contains("Lock the note again"), "{err}");
    assert!(!l.get(&id).unwrap().locked);
}

#[test]
fn deleted_notes_can_be_brought_back() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut l, clock) = lib_with_history(tmp.path());
    l.create_folder("", "Recipes").unwrap();
    let id = l.create("Recipes", "# Soup\n\nleeks\n").unwrap().id;
    let never_edited = l.create("", "# Scratch\n").unwrap().id;
    let other = l.create("", "# Other\n").unwrap().id;
    clock.advance(MIN);
    l.trash(&id).unwrap();
    l.trash(&never_edited).unwrap();
    l.purge(&id).unwrap();
    assert!(l.get(&id).is_none());
    assert_eq!(reasons(&l, &id), [Reason::Delete]);
    let gone = l.deleted_notes_with_history().unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].id, id);
    assert_eq!(gone[0].title, "Soup");
    assert_eq!(gone[0].versions, 1);

    // Emptying the trash keeps the rest too.
    clock.advance(MIN);
    l.empty_trash().unwrap();
    let gone: Vec<String> = l
        .deleted_notes_with_history()
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(gone, [never_edited.clone(), id.clone()]);

    // Bring the soup back: same id, back in its folder, out of the trash.
    let v = l.versions(&id).unwrap();
    let m = l.restore_version(&id, v[0].ts).unwrap();
    assert_eq!(m.id, id);
    assert_eq!(m.folder, "Recipes");
    assert_eq!(m.path, "Recipes/Soup.md");
    assert!(m.deleted.is_none());
    assert_eq!(l.read(&id).unwrap().body, "# Soup\n\nleeks\n");
    let gone = l.deleted_notes_with_history().unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].id, never_edited);
    assert!(l.get(&other).is_some());

    // A rescan doesn't lose it again.
    l.rescan().unwrap();
    assert!(l.get(&id).is_some());

    // Deleted notes are forgotten 90 days later.
    clock.advance(91 * 24 * 60 * MIN);
    l.prune_history().unwrap();
    assert!(l.deleted_notes_with_history().unwrap().is_empty());
    assert!(l.versions(&never_edited).unwrap().is_empty());
    // The note that came back keeps its versions.
    assert_eq!(l.versions(&id).unwrap().len(), 1);
}

#[test]
fn changes_by_other_programs_are_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut l, clock) = lib_with_history(tmp.path());
    let m = l.create("", "# List\n").unwrap();
    l.save_body(&m.id, "# List\n\n- milk\n").unwrap();
    let file = tmp.path().join("notes").join(&l.get(&m.id).unwrap().path);

    // Another program rewrites the note; the app notices on its next scan.
    clock.advance(MIN);
    let text = fs::read_to_string(&file).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&file, text.replace("- milk", "- bread")).unwrap();
    l.rescan().unwrap();
    assert_eq!(
        reasons(&l, &m.id),
        [Reason::External, Reason::Edit, Reason::Edit]
    );
    let all = bodies(&l, &m.id);
    assert_eq!(all[0], "# List\n\n- bread\n");
    assert_eq!(all[1], "# List\n\n- milk\n");
    assert!(l.versions(&m.id).unwrap()[0].current);

    // A second change soon after updates that version (one per 10 minutes).
    clock.advance(MIN);
    let text = fs::read_to_string(&file).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&file, text.replace("- bread", "- bread\n- jam")).unwrap();
    l.rescan().unwrap();
    assert_eq!(l.versions(&m.id).unwrap().len(), 3);
    assert_eq!(bodies(&l, &m.id)[0], "# List\n\n- bread\n- jam\n");

    // Notes deleted outside the app are remembered as deleted.
    fs::remove_file(&file).unwrap();
    l.rescan().unwrap();
    assert_eq!(l.deleted_notes_with_history().unwrap()[0].id, m.id);

    // New files from elsewhere aren't copied into history.
    fs::write(tmp.path().join("notes/New.md"), "# New\n").unwrap();
    l.rescan().unwrap();
    let new = l.metas().find(|m| m.title == "New").unwrap().id.clone();
    assert!(l.versions(&new).unwrap().is_empty());
}

#[test]
fn ai_edits_are_marked_and_share_the_apps_history() {
    let tmp = tempfile::tempdir().unwrap();
    let history = tmp.path().join("history");
    let notes = tmp.path().join("notes");

    // The app...
    let mut app = Library::open_in_memory(&notes).unwrap();
    app.set_history(Some(
        HistoryStore::open_for_folder(&history, &notes).unwrap(),
    ));
    let id = app.create("", "# Ideas\n").unwrap().id;
    app.save_body(&id, "# Ideas\n\n- mine\n").unwrap();

    // ...and the AI add-on, with its own index, on the same history.
    let mut ai = Library::open_in_memory(&notes).unwrap();
    let mut h = HistoryStore::open_for_folder(&history, &notes).unwrap();
    h.set_actor(Actor::Ai);
    ai.set_history(Some(h));
    ai.rescan().unwrap();
    ai.save_body(&id, "# Ideas\n\n- mine\n- from the AI\n")
        .unwrap();
    // The AI's own scans don't record the app's edits as "external".
    app.save_body(&id, "# Ideas\n\n- mine\n- from the AI\n- mine again\n")
        .unwrap();
    ai.rescan().unwrap();

    // The app sees the AI's version, not an "external" copy of it.
    app.rescan().unwrap();
    assert_eq!(
        reasons(&app, &id),
        [Reason::Edit, Reason::Ai, Reason::Edit, Reason::Edit]
    );
    assert_eq!(
        bodies(&app, &id),
        [
            "# Ideas\n\n- mine\n- from the AI\n- mine again\n",
            "# Ideas\n\n- mine\n- from the AI\n",
            "# Ideas\n\n- mine\n",
            "# Ideas\n",
        ]
    );
    assert_eq!(
        HistoryStore::file_for(&history, &notes).parent().unwrap(),
        history
    );
}

#[test]
fn without_history_nothing_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = Library::open_in_memory(tmp.path().join("notes")).unwrap();
    let id = l.create("", "# A\n").unwrap().id;
    l.save_body(&id, "# B\n").unwrap();
    l.purge(&id).unwrap();
    assert!(matches!(l.versions(&id), Err(Error::Invalid(_))));
    assert!(l.restore_version(&id, 1).is_err());
    assert_eq!(l.prune_history().unwrap(), 0);
}
