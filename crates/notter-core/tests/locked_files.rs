//! Locked notes: their pictures and files, older formats, copies, and edits
//! that race a lock change (see crate::lock).

use std::fs;
use std::path::Path;

use notter_core::lock::{self, KdfParams, KeyRing, LockKey, Secret};
use notter_core::{Library, note};

const FAST: KdfParams = KdfParams {
    m_cost: 64,
    t_cost: 1,
    p_cost: 1,
};

fn lib(dir: &Path) -> Library {
    Library::open_in_memory(dir.join("notes")).unwrap()
}

fn ring(password: &str) -> KeyRing {
    KeyRing::unlocked(
        Secret::from(password),
        LockKey::generate(password.as_bytes(), FAST).unwrap(),
    )
}

fn att_dir(dir: &Path) -> std::path::PathBuf {
    dir.join("notes/_attachments")
}

/// Names of the files in `_attachments` (hidden ones left out).
fn att_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(att_dir(dir))
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn name_of(link: &str) -> String {
    link.rsplit('/').next().unwrap().to_string()
}

/// Every `.locked` link in `text`: (file name, link).
fn locked_links(text: &str) -> Vec<(String, String)> {
    text.split("](")
        .skip(1)
        .filter_map(|rest| {
            let link = rest.split(')').next()?;
            let (name, _) = lock::parse_file_link(link)?;
            Some((name, link.to_string()))
        })
        .collect()
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsecret passport scan";
const PDF: &[u8] = b"%PDF-1.4 secret tax return";

#[test]
fn pictures_and_files_are_encrypted_with_the_note() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let folder = l.create_folder("", "Private").unwrap();
    let id = l.create(&folder, "# Passport\n\n").unwrap().id;
    let pic = l.save_attachment(&id, PNG, "png").unwrap();
    let pdf = l.save_attachment(&id, PDF, ".PDF").unwrap();
    assert!(pic.starts_with("../_attachments/") && pic.ends_with(".png"));
    let body = format!("# Passport\n\n![scan|300]({pic})\n\n[Tax return.pdf]({pdf})\n");
    l.save_body(&id, &body).unwrap();
    // Another, plain note shows the same picture: it keeps its plain copy.
    let other = l
        .create(
            "",
            &format!("# Trip\n\n![scan](_attachments/{})\n", name_of(&pic)),
        )
        .unwrap()
        .id;

    let m = l.lock_note(&id, &mut keys).unwrap();
    assert!(m.locked);
    let files = att_files(tmp.path());
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(files.contains(&name_of(&pic)), "still used by {other}");
    assert!(
        !files.contains(&name_of(&pdf)),
        "the PDF only this note used is gone"
    );
    let locked: Vec<&String> = files.iter().filter(|f| f.ends_with(".locked")).collect();
    assert_eq!(locked.len(), 2);
    for f in &locked {
        let bytes = fs::read(att_dir(tmp.path()).join(f)).unwrap();
        assert!(!bytes.windows(6).any(|w| w == b"secret"));
    }
    // Sync won't download the removed PDF again, nor write it back.
    assert!(l.list_attachments().unwrap().contains(&name_of(&pdf)));
    assert!(l.write_attachment(&name_of(&pdf), PDF).is_err());
    assert!(!att_dir(tmp.path()).join(name_of(&pdf)).exists());

    // Open: the links carry the keys; the files decrypt in memory.
    let doc = l.read_locked(&id, &mut keys).unwrap();
    assert!(doc.warning.is_none());
    let links = locked_links(&doc.body);
    assert_eq!(links.len(), 2);
    assert!(
        doc.body.contains("![scan|300](../_attachments/"),
        "{}",
        doc.body
    );
    assert!(doc.body.contains("[Tax return.pdf](../_attachments/"));
    let mut found = Vec::new();
    for (_, link) in &links {
        let (name, key) = lock::parse_file_link(link).unwrap();
        let f = l.open_locked_file(&name, &key).unwrap();
        found.push((f.ext.clone(), f.data.clone()));
    }
    found.sort();
    assert_eq!(
        found,
        vec![("pdf".into(), PDF.to_vec()), ("png".into(), PNG.to_vec())]
    );
    // Nothing of them in the note file either.
    let raw = l.read_raw(&id).unwrap();
    assert!(!raw.contains("_attachments") && !raw.contains("#k="));

    // Pasting into the locked note stores the picture encrypted right away.
    let pasted = l
        .save_attachment(&id, b"GIF89a pasted secret", "gif")
        .unwrap();
    let (pname, pkey) = lock::parse_file_link(&pasted).unwrap();
    assert!(pasted.starts_with("../_attachments/") && pname.ends_with(".locked"));
    assert_eq!(l.open_locked_file(&pname, &pkey).unwrap().ext, "gif");
    let body = format!("{}\n![]({pasted})\n", doc.body);
    l.save_locked(&id, &body, &mut keys).unwrap();

    // A new password: the files need nothing, their keys moved with the text.
    let new_key = LockKey::generate(b"password two", FAST).unwrap();
    let r = l
        .reencrypt_locked(&mut ring("password one"), &new_key)
        .unwrap();
    assert_eq!(r.reencrypted, 1);
    let mut keys2 = KeyRing::unlocked(Secret::from("password two"), new_key);
    let doc = l.read_locked(&id, &mut keys2).unwrap();
    for (name, link) in locked_links(&doc.body) {
        let (_, key) = lock::parse_file_link(&link).unwrap();
        l.open_locked_file(&name, &key).unwrap();
    }

    // Removing the lock gives plain files back (new names), plain links.
    let m = l.remove_lock(&id, &mut keys2).unwrap();
    assert!(!m.locked);
    let plain = l.read(&id).unwrap().body;
    assert!(
        !plain.contains(".locked") && !plain.contains("#k="),
        "{plain}"
    );
    let names: Vec<String> = plain
        .split("_attachments/")
        .skip(1)
        .map(|r| r.split(')').next().unwrap().to_string())
        .collect();
    assert_eq!(names.len(), 3);
    let mut back: Vec<Vec<u8>> = names
        .iter()
        .map(|n| fs::read(att_dir(tmp.path()).join(n)).unwrap())
        .collect();
    back.sort();
    let mut want = vec![PNG.to_vec(), PDF.to_vec(), b"GIF89a pasted secret".to_vec()];
    want.sort();
    assert_eq!(back, want);
    assert!(names.iter().any(|n| n.ends_with(".pdf")) && names.iter().any(|n| n.ends_with(".png")));
}

#[test]
fn removing_a_lock_waits_for_files_still_on_their_way() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let id = l.create("", "# Scan\n\n").unwrap().id;
    l.lock_note(&id, &mut keys).unwrap();
    let pic = l.save_attachment(&id, PNG, "png").unwrap();
    l.save_locked(&id, &format!("# Scan\n\n![]({pic})\n"), &mut keys)
        .unwrap();
    fs::remove_file(att_dir(tmp.path()).join(lock::parse_file_link(&pic).unwrap().0)).unwrap();
    let err = l.remove_lock(&id, &mut keys).unwrap_err();
    assert!(err.to_string().contains("hasn't arrived"));
    assert!(
        l.get(&id).unwrap().locked,
        "the key never lands in plain text"
    );
}

/// A note as Notter 0.5 locked it: format 1, the whole first line readable,
/// its picture a plain file.
fn write_v1_note(dir: &Path, id: &str, key: &LockKey, plain: &str, pic: &str) {
    fs::create_dir_all(att_dir(dir)).unwrap();
    fs::write(att_dir(dir).join(pic), PNG).unwrap();
    let sealed = lock::seal_v1(key, id, plain).unwrap();
    let body = lock::build_body(lock::title_line_text(plain), &sealed);
    let fm = note::FrontMatter {
        id: Some(id.into()),
        created: Some(1_700_000_000_000),
        updated: Some(1_700_000_000_000),
        locked: true,
        ..Default::default()
    };
    fs::write(dir.join("notes/Old.md"), note::serialize(&fm, "", &body)).unwrap();
}

#[test]
fn notes_locked_by_older_versions_open_and_are_brought_up_to_date() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let key = LockKey::generate(b"password one", FAST).unwrap();
    let plain = "Wi-Fi password is hunter2 and the router PIN is 0000\n\n![router](_attachments/01old.png)\n";
    write_v1_note(tmp.path(), "01OLDNOTE", &key, plain, "01old.png");
    l.rescan().unwrap();
    let old_key = key.info();
    let mut keys_old = KeyRing::unlocked(Secret::from("password one"), key);
    // It opens as before (the first line was readable).
    assert_eq!(
        l.get("01OLDNOTE").unwrap().title,
        "Wi-Fi password is hunter2 and the router PIN is 0000"
    );
    let doc = l.read_locked("01OLDNOTE", &mut keys_old).unwrap();
    assert_eq!(doc.body, plain);
    // Opened in this version: picture encrypted, readable line shortened.
    assert!(l.upgrade_locked("01OLDNOTE", &mut keys_old).unwrap());
    assert!(
        !l.upgrade_locked("01OLDNOTE", &mut keys_old).unwrap(),
        "once"
    );
    let m = l.get("01OLDNOTE").unwrap().clone();
    assert_eq!(m.title, "Wi-Fi password is hunter2 and the…");
    let raw = l.read_raw("01OLDNOTE").unwrap();
    assert!(raw.contains("\nv2\n") && !raw.contains("router PIN"));
    assert!(!att_dir(tmp.path()).join("01old.png").exists());
    let body = l.read_locked("01OLDNOTE", &mut keys_old).unwrap().body;
    assert!(body.starts_with("Wi-Fi password is hunter2 and the router PIN is 0000\n"));
    let (name, link) = locked_links(&body).pop().unwrap();
    let (_, k) = lock::parse_file_link(&link).unwrap();
    let f = l.open_locked_file(&name, &k).unwrap();
    assert_eq!((f.data.as_slice(), f.replaces.as_str()), (PNG, "01old.png"));
    // Same key as before: the password it needs didn't change.
    assert_eq!(l.locked_key_info("01OLDNOTE").unwrap(), old_key);
    assert!(l.read_locked("01OLDNOTE", &mut keys).is_ok());
}

#[test]
fn old_notes_without_anything_to_hide_stay_in_the_old_format() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let key = LockKey::generate(b"password one", FAST).unwrap();
    let sealed = lock::seal_v1(&key, "01OLD", "# Bank\n\nIBAN\n").unwrap();
    let fm = note::FrontMatter {
        id: Some("01OLD".into()),
        locked: true,
        ..Default::default()
    };
    fs::write(
        tmp.path().join("notes/Bank.md"),
        note::serialize(&fm, "", &lock::build_body("# Bank", &sealed)),
    )
    .unwrap();
    l.rescan().unwrap();
    let mut keys = KeyRing::unlocked(Secret::from("password one"), key);
    assert!(!l.upgrade_locked("01OLD", &mut keys).unwrap());
    assert!(
        l.read_raw("01OLD").unwrap().contains("\nv1\n"),
        "older devices can still open it"
    );
    assert_eq!(
        l.read_locked("01OLD", &mut keys).unwrap().body,
        "# Bank\n\nIBAN\n"
    );
}

#[test]
fn swapped_payloads_are_reported_and_our_copies_are_not() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let a = l.create("", "# Alpha\n\nalpha secret\n").unwrap().id;
    let b = l.create("", "# Beta\n\nbeta secret\n").unwrap().id;
    l.lock_note(&a, &mut keys).unwrap();
    l.lock_note(&b, &mut keys).unwrap();

    // Someone puts Alpha's encrypted part into Beta's file.
    let alpha = note::parse(&l.read_raw(&a).unwrap()).body;
    let beta_path = tmp.path().join("notes").join(&l.get(&b).unwrap().path);
    let beta = note::parse(&fs::read_to_string(&beta_path).unwrap());
    fs::write(&beta_path, note::serialize(&beta.fm, &beta.lead, &alpha)).unwrap();
    l.rescan().unwrap();
    let doc = l.read_locked(&b, &mut keys).unwrap();
    let warning = doc.warning.expect("a notice");
    assert!(
        warning.contains("copy of the locked note \u{201c}Alpha\u{201d}"),
        "{warning}"
    );
    // Saving binds it to Beta; the notice is gone.
    l.save_locked(&b, &format!("{}edited\n", doc.body), &mut keys)
        .unwrap();
    assert!(l.read_locked(&b, &mut keys).unwrap().warning.is_none());

    // Duplicate: a copy we made opens without a notice, titled "(copy)".
    let copy = l.duplicate(&a).unwrap();
    assert!(copy.locked);
    assert_eq!(copy.title, "Alpha (copy)");
    let doc = l.read_locked(&copy.id, &mut keys).unwrap();
    assert!(doc.warning.is_none());
    assert_eq!(doc.body, "# Alpha (copy)\n\nalpha secret\n");
    assert!(
        l.read_raw(&copy.id)
            .unwrap()
            .contains(&format!("locked-copy-of: {a}"))
    );
    // Its first save binds it to its own id and drops the marker.
    l.save_locked(&copy.id, &format!("{}more\n", doc.body), &mut keys)
        .unwrap();
    let raw = l.read_raw(&copy.id).unwrap();
    assert!(!raw.contains("locked-copy-of"));
    let sealed = lock::parse_body(&note::parse(&raw).body).unwrap().sealed;
    assert_eq!(sealed.note_id, copy.id);
}

#[test]
fn an_edit_never_turns_into_plain_text_when_the_lock_changes_underneath() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let id = l.create("", "# Vault\n\ncodes\n").unwrap().id;
    l.lock_note(&id, &mut keys).unwrap();
    let doc = l.read_locked(&id, &mut keys).unwrap();

    // Sync (or anyone with the files) replaces it with an "unlocked" version.
    let path = tmp.path().join("notes").join(&doc.meta.path);
    let mut fm = note::parse(&fs::read_to_string(&path).unwrap()).fm;
    fm.locked = false;
    fs::write(&path, note::serialize(&fm, "", "# Vault\n\nfiller\n")).unwrap();
    l.rescan().unwrap();
    assert!(!l.get(&id).unwrap().locked);

    // The editor (which loaded it locked) saves: a new locked note, never plain text.
    let typed = "# Vault\n\ncodes 1234\n";
    let m = l.save_locked(&id, typed, &mut keys).unwrap();
    assert_ne!(m.id, id);
    assert!(m.locked);
    assert_eq!(m.title, "Vault (locked copy)");
    assert_eq!(
        l.read_locked(&m.id, &mut keys).unwrap().body,
        "# Vault (locked copy)\n\ncodes 1234\n"
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("1234"));
    for e in fs::read_dir(tmp.path().join("notes")).unwrap().flatten() {
        if e.path().is_file() {
            assert!(!fs::read_to_string(e.path()).unwrap().contains("1234"));
        }
    }
    // A plain save of a note that is locked now is refused.
    assert!(l.save_body(&m.id, "plain").is_err());
}

#[test]
fn held_conflict_copies_get_locked() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let locked = l.create("", "# Plan\n\nx\n").unwrap().id;
    l.lock_note(&locked, &mut keys).unwrap();
    // What sync writes for a plain copy of a note locked elsewhere.
    let other = l.read_raw(&locked).unwrap();
    let fm = note::FrontMatter {
        id: Some("01HELDCOPY".into()),
        ..Default::default()
    };
    let mut copy = note::serialize(&fm, "", "# Plan (conflict)\n\nmy edit\n");
    assert!(lock::hold_copy(&mut copy, &other));
    l.write_raw("Plan (conflict).md", &copy).unwrap();
    assert!(l.get("01HELDCOPY").unwrap().held());
    assert_eq!(l.held_notes(), vec!["01HELDCOPY".to_string()]);
    let done = l.lock_held(&mut keys).unwrap();
    assert_eq!(done.len(), 1);
    let m = l.get("01HELDCOPY").unwrap();
    assert!(m.locked && !m.held());
    assert!(!l.read_raw("01HELDCOPY").unwrap().contains("lock-pending"));
    assert!(l.held_notes().is_empty());
}

#[test]
fn a_retired_picture_comes_back_when_a_plain_note_links_it_again() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    let id = l.create("", "# Pic\n\n").unwrap().id;
    let pic = l.save_attachment(&id, PNG, "png").unwrap();
    l.save_body(&id, &format!("# Pic\n\n![]({pic})\n")).unwrap();
    l.lock_note(&id, &mut keys).unwrap();
    let name = name_of(&pic);
    assert!(l.write_attachment(&name, PNG).is_err());
    // A plain note from another device (or a restored version) links it.
    l.create("", &format!("# Elsewhere\n\n![](_attachments/{name})\n"))
        .unwrap();
    l.write_attachment(&name, PNG).unwrap();
    assert!(att_dir(tmp.path()).join(&name).exists());
}

#[test]
fn another_device_lets_its_plain_copy_go_once_it_sees_the_locked_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut l = lib(tmp.path());
    let mut keys = ring("password one");
    // This device still has the plain picture (synced before the note was
    // locked elsewhere) and the locked note whose file replaced it.
    fs::create_dir_all(att_dir(tmp.path())).unwrap();
    fs::write(att_dir(tmp.path()).join("01plain.png"), PNG).unwrap();
    let id = l.create("", "# Scan\n\n").unwrap().id;
    l.lock_note(&id, &mut keys).unwrap();
    let name = lock::new_file_name();
    let (bytes, key) = lock::seal_file(&name, "png", "01plain.png", PNG).unwrap();
    fs::write(att_dir(tmp.path()).join(&name), bytes).unwrap();
    let f = l.open_locked_file(&name, &key).unwrap();
    assert_eq!(f.replaces, "01plain.png");
    // A plain note still using it keeps it…
    let user = l
        .create("", "# Uses it\n\n![](_attachments/01plain.png)\n")
        .unwrap()
        .id;
    assert!(!l.retire_if_unused(&f.replaces, &mut keys));
    assert!(att_dir(tmp.path()).join("01plain.png").exists());
    // …otherwise it goes, and sync won't bring it back.
    l.save_body(&user, "# Uses it\n\nnot any more\n").unwrap();
    assert!(l.retire_if_unused(&f.replaces, &mut keys));
    assert!(!att_dir(tmp.path()).join("01plain.png").exists());
    assert!(
        l.list_attachments()
            .unwrap()
            .contains(&"01plain.png".to_string())
    );
    // Locked notes it can't read (another password) keep it to be safe.
    fs::write(att_dir(tmp.path()).join("01other.png"), PNG).unwrap();
    let foreign = l.create("", "# F\n\nx\n").unwrap().id;
    l.lock_note(&foreign, &mut ring("another password"))
        .unwrap();
    assert!(!l.retire_if_unused("01other.png", &mut keys));
}

/// Locked files sync like any attachment (opaque bytes), and a picture
/// removed when its note was locked doesn't come back.
#[cfg(feature = "sync")]
#[tokio::test]
async fn locked_files_sync_as_they_are() {
    use notter_core::sync::{BackendConfig, SyncConfig, SyncEngine};
    use object_store::memory::InMemory;
    use std::sync::{Arc, Mutex};

    let store = Arc::new(InMemory::new());
    let dev = || {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory(dir.path().join("notes")).unwrap();
        let engine = SyncEngine::new(
            SyncConfig {
                backend: BackendConfig::Memory(store.clone()),
                device_name: "Dev".into(),
                passphrase: None,
            },
            dir.path().join("state"),
        )
        .unwrap();
        (dir, Mutex::new(lib), engine)
    };
    let (da, a, ea) = dev();
    let (_db, b, eb) = dev();
    let mut ka = ring("password one");
    let mut kb = ring("password one");
    let id = a.lock().unwrap().create("", "# Scan\n\n").unwrap().id;
    let pic = a.lock().unwrap().save_attachment(&id, PNG, "png").unwrap();
    a.lock()
        .unwrap()
        .save_body(&id, &format!("# Scan\n\n![]({pic})\n"))
        .unwrap();
    ea.sync(&a).await.unwrap();
    eb.sync(&b).await.unwrap();
    // Locked after the plain picture was synced.
    a.lock().unwrap().lock_note(&id, &mut ka).unwrap();
    assert!(!att_dir(da.path()).join(name_of(&pic)).exists());
    ea.sync(&a).await.unwrap();
    ea.sync(&a).await.unwrap();
    assert!(
        !att_dir(da.path()).join(name_of(&pic)).exists(),
        "sync didn't bring the plain copy back"
    );
    eb.sync(&b).await.unwrap();
    let doc = b.lock().unwrap().read_locked(&id, &mut kb).unwrap();
    let (name, link) = locked_links(&doc.body).pop().unwrap();
    let (_, key) = lock::parse_file_link(&link).unwrap();
    let f = b.lock().unwrap().open_locked_file(&name, &key).unwrap();
    assert_eq!(f.data, PNG);
    // That device lets its plain copy go once it has seen the locked one.
    assert!(b.lock().unwrap().retire_if_unused(&f.replaces, &mut kb));
}
