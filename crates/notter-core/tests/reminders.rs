//! Reminders through the library: the index stays right after saves, trash,
//! restore, purge, external edits and locking, and the change hook fires when
//! (and only when) they change.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::NaiveDateTime;
use notter_core::Library;
use notter_core::lock::{KdfParams, KeyRing, LockKey, Secret};
use notter_core::note::{HAS_REMINDER, flags};

fn lib(dir: &Path) -> Library {
    Library::open_in_memory(dir.join("notes")).unwrap()
}

fn at(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

/// (note title, due, text) of the reminders not ticked off.
fn listed(l: &Library) -> Vec<(String, String, String)> {
    l.reminders(at("2026-01-01 00:00"))
        .unwrap()
        .into_iter()
        .map(|r| (r.title, r.due, r.text))
        .collect()
}

fn row(title: &str, due: &str, text: &str) -> (String, String, String) {
    (title.into(), due.into(), text.into())
}

/// Counts calls of the reminders hook.
fn counter(l: &mut Library) -> Arc<AtomicUsize> {
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    l.set_reminders_hook(Some(Arc::new(move || {
        c.fetch_add(1, Ordering::SeqCst);
    })));
    n
}

const FAST: KdfParams = KdfParams {
    m_cost: 64,
    t_cost: 1,
    p_cost: 1,
};

#[test]
fn reminders_follow_saves_ticks_and_trash() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let hook = counter(&mut l);
    let a = l
        .create(
            "",
            "# Errands\n\n- [ ] Call the dentist ⏰ 2026-12-01 09:00\n- [ ] Bins ⏰ 2026-11-30\n\n`⏰ 2026-12-01 08:00` is code\n\n⏳ 2026-12-25\n",
        )
        .unwrap();
    let b = l
        .create("Work", "# Report\n\nSend it ⏰ 2026-12-01 09:00\n")
        .unwrap();
    assert_eq!(
        listed(&l),
        [
            row("Errands", "2026-11-30 09:00", "Bins"),
            row("Errands", "2026-12-01 09:00", "Call the dentist"),
            row("Report", "2026-12-01 09:00", "Send it"),
        ]
    );
    assert_eq!(hook.load(Ordering::SeqCst), 2);
    assert!(a.flags & HAS_REMINDER != 0);

    // Typing elsewhere in the note doesn't touch them (no hook call).
    l.save_body(
        &a.id,
        "# Errands\n\n- [ ] Call the dentist ⏰ 2026-12-01 09:00\n- [ ] Bins ⏰ 2026-11-30\n\nMore text\n\n⏳ 2026-12-25\n",
    )
    .unwrap();
    assert_eq!(hook.load(Ordering::SeqCst), 2);

    // Ticking the box: done, no longer listed.
    let a2 = l
        .save_body(
            &a.id,
            "# Errands\n\n- [x] Call the dentist ⏰ 2026-12-01 09:00\n- [x] Bins ⏰ 2026-11-30\n",
        )
        .unwrap();
    assert_eq!(hook.load(Ordering::SeqCst), 3);
    assert_eq!(listed(&l), [row("Report", "2026-12-01 09:00", "Send it")]);
    assert_eq!(a2.flags & HAS_REMINDER, 0);

    // A new title for a note with reminders also counts (notifications show it).
    l.save_body(&b.id, "# Monthly report\n\nSend it ⏰ 2026-12-01 09:00\n")
        .unwrap();
    assert_eq!(hook.load(Ordering::SeqCst), 4);

    // Recently Deleted: none; restored: back.
    l.trash(&b.id).unwrap();
    assert!(listed(&l).is_empty());
    assert_eq!(hook.load(Ordering::SeqCst), 5);
    l.restore(&b.id).unwrap();
    assert_eq!(
        listed(&l),
        [row("Monthly report", "2026-12-01 09:00", "Send it")]
    );
    // Purged from the trash: nothing to say (it had none there).
    l.trash(&b.id).unwrap();
    let calls = hook.load(Ordering::SeqCst);
    l.purge(&b.id).unwrap();
    assert_eq!(hook.load(Ordering::SeqCst), calls);
}

#[test]
fn queries_for_the_scheduler() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    l.create(
        "",
        "# A\n\none ⏰ 2026-12-01 09:00\ntwo ⏰ 2026-12-01 09:30\n- [x] done ⏰ 2026-12-01 09:15\n",
    )
    .unwrap();
    l.create("", "# B\n\nthree ⏰ 2026-12-02\n").unwrap();
    let due = |from: &str, to: &str| -> Vec<String> {
        l.reminders_due(at(from), at(to), false)
            .unwrap()
            .into_iter()
            .map(|r| r.text)
            .collect()
    };
    assert_eq!(due("2026-12-01 09:00", "2026-12-01 09:30"), ["one", "two"]);
    assert_eq!(due("2026-12-01 09:01", "2026-12-01 23:59"), ["two"]);
    assert!(due("2026-12-03 00:00", "2026-12-04 00:00").is_empty());
    let next = |after: &str| l.next_reminder_after(at(after), false).unwrap();
    assert_eq!(next("2026-12-01 08:00"), Some(at("2026-12-01 09:00")));
    // The minute of `after` itself is over (the done one at 09:15 doesn't count).
    assert_eq!(next("2026-12-01 09:00"), Some(at("2026-12-01 09:30")));
    assert_eq!(next("2026-12-01 09:30"), Some(at("2026-12-02 09:00")));
    assert_eq!(next("2026-12-02 09:00"), None);
}

#[test]
fn repeating_reminders_and_countdowns() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    l.create(
        "",
        "# Habits\n\nStretch ⏰ 2026-12-01 08:00 🔁 every day\n- [ ] Pay rent ⏰ 2026-12-01 10:00 🔁 every month\nLaunch ⏳ 2026-12-02 18:00\nNew year ⏳ 2027-01-01\nSober ⏱ 2026-01-01\n",
    )
    .unwrap();
    let due = |from: &str, to: &str, countdowns: bool| -> Vec<(String, String)> {
        l.reminders_due(at(from), at(to), countdowns)
            .unwrap()
            .into_iter()
            .map(|r| (r.due, r.text))
            .collect()
    };
    let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    // Every day from the first time; the to-do only at the time written;
    // countdowns only when asked for.
    assert_eq!(
        due("2026-12-01 00:00", "2026-12-03 23:59", false),
        pairs(&[
            ("2026-12-01 08:00", "Stretch"),
            ("2026-12-01 10:00", "Pay rent"),
            ("2026-12-02 08:00", "Stretch"),
            ("2026-12-03 08:00", "Stretch"),
        ])
    );
    assert_eq!(
        due("2026-12-02 12:00", "2026-12-02 23:59", true),
        pairs(&[("2026-12-02 18:00", "Launch")])
    );
    assert!(due("2026-11-01 00:00", "2026-11-30 23:59", true).is_empty());
    // A countdown without a time notifies at 09:00.
    assert_eq!(
        due("2027-01-01 00:00", "2027-01-01 23:59", true),
        pairs(&[
            ("2027-01-01 08:00", "Stretch"),
            ("2027-01-01 09:00", "New year")
        ])
    );
    let next =
        |after: &str, countdowns: bool| l.next_reminder_after(at(after), countdowns).unwrap();
    assert_eq!(
        next("2026-12-02 08:00", false),
        Some(at("2026-12-03 08:00"))
    );
    assert_eq!(next("2026-12-02 12:00", true), Some(at("2026-12-02 18:00")));
    // The list: repeating ones at their next time, no countdowns.
    let list: Vec<(String, String)> = l
        .reminders(at("2026-12-05 09:00"))
        .unwrap()
        .into_iter()
        .map(|r| (r.due, r.text))
        .collect();
    assert_eq!(
        list,
        pairs(&[
            ("2026-12-01 10:00", "Pay rent"),
            ("2026-12-06 08:00", "Stretch")
        ])
    );
    // has:reminder isn't for countdowns.
    assert_eq!(flags("Launch ⏳ 2026-12-02 18:00"), 0);
}

#[test]
fn external_edits_and_deletes_update_reminders() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("notes");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Trip.md"),
        "---\nid: 01TRIP\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-01T00:00:00Z\npinned: false\n---\n# Trip\n\nPack ⏰ 2026-12-20 18:00\n",
    )
    .unwrap();
    let mut l = lib(tmp.path());
    let hook = counter(&mut l);
    l.rescan().unwrap();
    assert_eq!(listed(&l), [row("Trip", "2026-12-20 18:00", "Pack")]);
    assert_eq!(hook.load(Ordering::SeqCst), 1);

    // Another program (or sync) changes the time. (One more line, so the file's
    // size changes too: a rescan skips files whose size and time look the same,
    // and both writes can land within the same instant.)
    fs::write(
        dir.join("Trip.md"),
        "---\nid: 01TRIP\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-02T00:00:00Z\npinned: false\n---\n# Trip\n\nPack ⏰ 2026-12-20 19:00\n\n",
    )
    .unwrap();
    l.rescan().unwrap();
    assert_eq!(listed(&l), [row("Trip", "2026-12-20 19:00", "Pack")]);
    assert_eq!(hook.load(Ordering::SeqCst), 2);

    // The file is deleted.
    fs::remove_file(dir.join("Trip.md")).unwrap();
    l.rescan().unwrap();
    assert!(listed(&l).is_empty());
    assert_eq!(hook.load(Ordering::SeqCst), 3);
}

#[test]
fn locked_notes_have_no_reminders() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let hook = counter(&mut l);
    let mut keys = KeyRing::unlocked(Secret::from("pw"), LockKey::generate(b"pw", FAST).unwrap());
    let n = l
        .create("", "# Secret plan\n\nSurprise ⏰ 2026-12-24 20:00\n")
        .unwrap();
    assert_eq!(listed(&l).len(), 1);
    l.lock_note(&n.id, &mut keys).unwrap();
    assert!(listed(&l).is_empty());
    assert_eq!(hook.load(Ordering::SeqCst), 2);
    let locked = l.get(&n.id).unwrap().clone();
    assert_eq!(locked.flags & HAS_REMINDER, 0);
    l.save_locked(
        &n.id,
        "# Secret plan\n\nSurprise ⏰ 2026-12-25 20:00\n",
        &mut keys,
    )
    .unwrap();
    assert!(listed(&l).is_empty());
    l.remove_lock(&n.id, &mut keys).unwrap();
    assert_eq!(
        listed(&l),
        [row("Secret plan", "2026-12-25 20:00", "Surprise")]
    );
    assert_eq!(flags("Surprise ⏰ 2026-12-25 20:00"), HAS_REMINDER);
}

#[test]
fn reminders_survive_reopening_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.sqlite");
    {
        let mut l = Library::open(tmp.path().join("notes"), &index).unwrap();
        l.create("", "# Keep\n\nRenew passport ⏰ 2027-01-10 10:00\n")
            .unwrap();
    }
    let l = Library::open(tmp.path().join("notes"), &index).unwrap();
    assert_eq!(
        listed(&l),
        [row("Keep", "2027-01-10 10:00", "Renew passport")]
    );
}
