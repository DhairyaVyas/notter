//! Sync scenarios: several "devices" (libraries in temp folders) syncing
//! through one shared store (in memory, unless stated otherwise).

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path as FsPath;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use futures_util::TryStreamExt;
use futures_util::stream::BoxStream;
use notter_core::sync::{BackendConfig, SyncConfig, SyncEngine, SyncReport};
use notter_core::{Error, Library, NoteMeta, note};
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{
    CopyOptions, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta, ObjectStore,
    PutMode, PutMultipartOptions, PutOptions, PutPayload, PutResult,
};

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

struct Dev {
    dir: tempfile::TempDir,
    lib: Mutex<Library>,
    engine: SyncEngine,
}

fn dev_with(backend: BackendConfig, name: &str, passphrase: Option<&str>) -> Dev {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open_in_memory(dir.path().join("notes")).unwrap();
    let engine = SyncEngine::new(
        SyncConfig {
            backend,
            device_name: name.into(),
            passphrase: passphrase.map(Into::into),
        },
        dir.path().join("state"),
    )
    .unwrap();
    Dev {
        dir,
        lib: Mutex::new(lib),
        engine,
    }
}

fn dev(store: &Arc<InMemory>, name: &str) -> Dev {
    dev_with(BackendConfig::Memory(store.clone()), name, None)
}

impl Dev {
    fn l(&self) -> MutexGuard<'_, Library> {
        self.lib.lock().unwrap()
    }

    async fn sync(&self) -> SyncReport {
        self.engine.sync(&self.lib).await.expect("sync")
    }

    fn create(&self, folder: &str, body: &str) -> String {
        self.l().create(folder, body).unwrap().id
    }

    fn edit(&self, id: &str, body: &str) {
        self.l().save_body(id, body).unwrap();
    }

    fn body(&self, id: &str) -> String {
        self.l().read(id).unwrap().body
    }

    fn meta(&self, id: &str) -> NoteMeta {
        self.l()
            .get(id)
            .unwrap_or_else(|| panic!("note {id} missing"))
            .clone()
    }

    /// id -> full file text of every note.
    fn texts(&self) -> BTreeMap<String, String> {
        let l = self.l();
        l.metas()
            .map(|m| (m.id.clone(), l.read_raw(&m.id).unwrap()))
            .collect()
    }

    /// relative path -> text of every .md file on disk (to catch stray duplicates).
    fn files(&self) -> BTreeMap<String, String> {
        let root = self.dir.path().join("notes");
        let mut out = BTreeMap::new();
        for e in walk(&root) {
            if e.extension().is_some_and(|x| x == "md") {
                let rel = e
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read_to_string(&e).unwrap());
            }
        }
        out
    }

    fn titles(&self) -> Vec<String> {
        let mut t: Vec<String> = self.l().metas().map(|m| m.title.clone()).collect();
        t.sort();
        t
    }

    fn by_title(&self, title: &str) -> NoteMeta {
        self.l()
            .metas()
            .find(|m| m.title == title)
            .unwrap_or_else(|| panic!("no note titled {title:?}"))
            .clone()
    }
}

fn walk(dir: &FsPath) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// Syncs every device a few rounds and checks that they all agree.
async fn converge(devs: &[&Dev]) {
    for _ in 0..2 {
        for d in devs {
            d.sync().await;
        }
    }
    let first = devs[0].texts();
    for d in &devs[1..] {
        assert_eq!(d.texts(), first, "devices disagree");
    }
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

async fn remote_objects(store: &InMemory) -> BTreeMap<String, Vec<u8>> {
    let metas: Vec<ObjectMeta> = store.list(None).try_collect().await.unwrap();
    let mut out = BTreeMap::new();
    for m in metas {
        let bytes = store
            .get_opts(&m.location, GetOptions::default())
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        out.insert(m.location.to_string(), bytes.to_vec());
    }
    out
}

async fn manifest_json(store: &InMemory) -> serde_json::Value {
    let objs = remote_objects(store).await;
    serde_json::from_slice(&objs[".notter/manifest.json"]).unwrap()
}

/// A store wrapper that counts writes and can fail on demand.
#[derive(Debug)]
struct TestStore {
    inner: Arc<InMemory>,
    puts: AtomicUsize,
    /// Fail every put once this many puts have happened.
    fail_after: AtomicUsize,
    fail_manifest: AtomicBool,
    /// Like a hostile server: reports this size for objects whose path ends
    /// with the given text (the bytes sent stay what they are).
    claim_size: Mutex<Option<(String, u64)>>,
    /// Crash (panic) on every download.
    panic_on_get: AtomicBool,
    /// Say every object was last changed two days ago.
    backdate: AtomicBool,
    /// Answer this many note uploads (encrypted layout) with "423 Locked" from
    /// the folder creation (a WebDAV server busy with parallel uploads into a
    /// new folder).
    locked_puts: AtomicUsize,
    /// When an object whose path ends with the given text is downloaded, write
    /// this text into this local file first (another program editing the note
    /// while a sync is under way).
    on_get_write: Mutex<Option<(String, std::path::PathBuf, String)>>,
}

impl TestStore {
    fn new(inner: Arc<InMemory>) -> Arc<Self> {
        Arc::new(TestStore {
            inner,
            puts: AtomicUsize::new(0),
            fail_after: AtomicUsize::new(usize::MAX),
            fail_manifest: AtomicBool::new(false),
            claim_size: Mutex::new(None),
            panic_on_get: AtomicBool::new(false),
            backdate: AtomicBool::new(false),
            locked_puts: AtomicUsize::new(0),
            on_get_write: Mutex::new(None),
        })
    }
    fn puts(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }
}

impl fmt::Display for TestStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TestStore")
    }
}

/// Takes one from a counter that is above zero.
fn take_one(n: &AtomicUsize) -> bool {
    let mut cur = n.load(Ordering::SeqCst);
    while cur > 0 {
        match n.compare_exchange(cur, cur - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(now) => cur = now,
        }
    }
    false
}

fn injected(path: &Path) -> object_store::Error {
    object_store::Error::Generic {
        store: "TestStore",
        source: format!("injected failure writing {path}").into(),
    }
}

#[async_trait]
impl ObjectStore for TestStore {
    async fn put_opts(
        &self,
        location: &Path,
        payload: PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        if self.fail_manifest.load(Ordering::SeqCst)
            && location.as_ref().starts_with(".notter/manifest")
        {
            return Err(injected(location));
        }
        let n = self.puts.fetch_add(1, Ordering::SeqCst);
        if n >= self.fail_after.load(Ordering::SeqCst) {
            return Err(injected(location));
        }
        if location.as_ref().starts_with(".notter/e/") && take_one(&self.locked_puts) {
            return Err(object_store::Error::Generic {
                store: "HTTP",
                source: format!("Error performing MKCOL http://10.0.2.2:8091/notes/{location} - Server returned non-2xx status code: 423 Locked: Locked").into(),
            });
        }
        self.inner.put_opts(location, payload, opts).await
    }
    async fn put_multipart_opts(
        &self,
        location: &Path,
        opts: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        self.inner.put_multipart_opts(location, opts).await
    }
    async fn get_opts(
        &self,
        location: &Path,
        options: GetOptions,
    ) -> object_store::Result<GetResult> {
        if self.panic_on_get.load(Ordering::SeqCst) {
            panic!("injected crash reading {location}");
        }
        let write = self.on_get_write.lock().unwrap().clone();
        if let Some((suffix, file, text)) = write
            && location.as_ref().ends_with(&suffix)
        {
            std::fs::write(&file, text).unwrap();
            *self.on_get_write.lock().unwrap() = None;
        }
        let mut r = self.inner.get_opts(location, options).await?;
        let claim = self.claim_size.lock().unwrap().clone();
        if let Some((suffix, size)) = claim
            && location.as_ref().ends_with(&suffix)
        {
            r.meta.size = size;
        }
        if self.backdate.load(Ordering::SeqCst) {
            r.meta.last_modified -= chrono::Duration::days(2);
        }
        Ok(r)
    }
    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<Path>>,
    ) -> BoxStream<'static, object_store::Result<Path>> {
        self.inner.delete_stream(locations)
    }
    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list(prefix)
    }
    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> object_store::Result<ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }
    async fn copy_opts(
        &self,
        from: &Path,
        to: &Path,
        options: CopyOptions,
    ) -> object_store::Result<()> {
        self.inner.copy_opts(from, to, options).await
    }
}

fn custom(store: &Arc<TestStore>, cas: bool) -> BackendConfig {
    BackendConfig::Custom {
        store: store.clone(),
        conditional_writes: cas,
    }
}

const PLAN: &str = "# Plan\n\nline one\n\nline two\n\nline three\n";

// ---------------------------------------------------------------------------
// Edits on two devices
// ---------------------------------------------------------------------------

#[tokio::test]
async fn non_overlapping_edits_merge_cleanly() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", PLAN);
    a.sync().await;
    assert_eq!(b.sync().await.downloaded, 1);
    assert_eq!(b.body(&id), PLAN);

    a.edit(&id, "# Plan\n\nline ONE\n\nline two\n\nline three\n");
    b.edit(&id, "# Plan\n\nline one\n\nline two\n\nline THREE\n");
    a.sync().await;
    let r = b.sync().await;
    assert_eq!(r.merged, 1);
    assert!(r.conflicts.is_empty());
    converge(&[&a, &b]).await;

    let merged = "# Plan\n\nline ONE\n\nline two\n\nline THREE\n";
    assert_eq!(a.body(&id), merged);
    assert_eq!(b.body(&id), merged);
    assert_eq!(a.files().len(), 1);
    assert_eq!(b.files().len(), 1);
    assert_eq!(a.files(), b.files());
}

/// Another program (an editor, or the Android background job's own Library
/// while the app is open) changes the file after the sync looked at it but
/// before the download is written: the sync must leave the file alone and
/// merge the two next time, not overwrite the edit.
#[tokio::test]
async fn edit_on_disk_during_a_sync_is_not_overwritten() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev_with(custom(&ts, true), "Laptop", None);
    let b = dev(&mem, "Phone");
    let id = a.create("", PLAN);
    a.sync().await;
    b.sync().await;

    b.edit(&id, "# Plan\n\nline ONE\n\nline two\n\nline three\n");
    b.sync().await;

    // While the laptop downloads the phone's version, an editor saves the file.
    let file = a.dir.path().join("notes").join(&a.meta(&id).path);
    let outside = a
        .l()
        .read_raw(&id)
        .unwrap()
        .replace("line three", "line three, edited elsewhere");
    *ts.on_get_write.lock().unwrap() = Some((a.meta(&id).path, file.clone(), outside.clone()));
    let r = a.sync().await;
    assert!(ts.on_get_write.lock().unwrap().is_none(), "hook didn't run");
    assert_eq!(r.downloaded, 0);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);

    // The next syncs merge both edits.
    converge(&[&a, &b]).await;
    let merged = "# Plan\n\nline ONE\n\nline two\n\nline three, edited elsewhere\n";
    assert_eq!(a.body(&id), merged);
    assert_eq!(b.body(&id), merged);
}

#[tokio::test]
async fn overlapping_edits_keep_both_versions() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", PLAN);
    a.sync().await;
    b.sync().await;

    a.edit(
        &id,
        "# Plan\n\nline one\n\nline two from the laptop\n\nline three\n",
    );
    b.edit(
        &id,
        "# Plan\n\nline one\n\nline two from the phone\n\nline three\n",
    );
    a.sync().await;
    let r = b.sync().await;
    assert_eq!(r.conflicts, vec!["Plan".to_string()]);
    converge(&[&a, &b]).await;

    for d in [&a, &b] {
        // The original takes the version that reached the storage first.
        assert_eq!(
            d.body(&id),
            "# Plan\n\nline one\n\nline two from the laptop\n\nline three\n"
        );
        let copy_title = format!("Plan (conflict – Phone – {})", today());
        let copy = d.by_title(&copy_title);
        assert_ne!(copy.id, id);
        assert_eq!(
            d.body(&copy.id),
            format!("# {copy_title}\n\nline one\n\nline two from the phone\n\nline three\n")
        );
        assert_eq!(copy.path, format!("{copy_title}.md"));
        assert_eq!(d.l().len(), 2);
    }
    // Syncing again doesn't create more copies.
    converge(&[&a, &b]).await;
    assert_eq!(a.l().len(), 2);
}

// ---------------------------------------------------------------------------
// Locked notes
// ---------------------------------------------------------------------------

mod locked {
    use super::*;
    use notter_core::lock::{self, KdfParams, KeyRing, LockKey, Secret};

    const FAST: KdfParams = KdfParams {
        m_cost: 64,
        t_cost: 1,
        p_cost: 1,
    };

    /// Two sessions with the same password (each device has its own salt).
    fn rings() -> (KeyRing, KeyRing) {
        let ring =
            || KeyRing::unlocked(Secret::from("pw"), LockKey::generate(b"pw", FAST).unwrap());
        (ring(), ring())
    }

    /// Every locked file on the device opens and none contains `words`.
    fn check_files(d: &Dev, ring: &mut KeyRing, words: &[&str]) {
        for (path, text) in d.files() {
            for w in words {
                assert!(!text.contains(w), "{path} contains {w:?}");
            }
        }
        let ids: Vec<String> = d
            .l()
            .metas()
            .filter(|m| m.locked)
            .map(|m| m.id.clone())
            .collect();
        for id in ids {
            d.l()
                .read_locked(&id, ring)
                .unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }

    #[tokio::test]
    async fn locked_note_edited_on_both_devices_keeps_both_versions() {
        let store = Arc::new(InMemory::new());
        let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
        let (mut ka, mut kb) = rings();
        let id = a.create("", PLAN);
        a.l().lock_note(&id, &mut ka).unwrap();
        a.sync().await;
        assert_eq!(b.sync().await.downloaded, 1);
        assert!(b.meta(&id).locked);
        assert_eq!(b.l().read_locked(&id, &mut kb).unwrap().body, PLAN);

        // Edits that would merge cleanly in a normal note.
        let laptop = "# Plan\n\nline ONE\n\nline two\n\nline three\n";
        let phone = "# Plan\n\nline one\n\nline two\n\nline THREE\n";
        a.l().save_locked(&id, laptop, &mut ka).unwrap();
        b.l().save_locked(&id, phone, &mut kb).unwrap();
        a.sync().await;
        let r = b.sync().await;
        assert_eq!(r.merged, 0);
        assert_eq!(r.conflicts, vec!["Plan".to_string()]);
        converge(&[&a, &b]).await;

        let copy_title = format!("Plan (conflict – Phone – {})", today());
        for (d, ring) in [(&a, &mut ka), (&b, &mut kb)] {
            assert_eq!(d.l().len(), 2);
            assert_eq!(d.l().read_locked(&id, ring).unwrap().body, laptop);
            let copy = d.by_title(&copy_title);
            assert!(copy.locked);
            assert_eq!(copy.path, format!("{copy_title}.md"));
            // The copy opens (its payload still names the original note) and
            // shows the renamed title.
            assert_eq!(
                d.l().read_locked(&copy.id, ring).unwrap().body,
                phone.replacen("# Plan", &format!("# {copy_title}"), 1)
            );
            check_files(d, ring, &["ONE", "THREE", "line"]);
        }
        // Saving the copy works and syncs like any edit.
        let copy = a.by_title(&copy_title);
        a.l()
            .save_locked(&copy.id, &format!("# {copy_title}\n\nkept\n"), &mut ka)
            .unwrap();
        converge(&[&a, &b]).await;
        assert_eq!(
            b.l().read_locked(&copy.id, &mut kb).unwrap().body,
            format!("# {copy_title}\n\nkept\n")
        );
    }

    #[tokio::test]
    async fn locked_on_one_device_edited_on_the_other() {
        let store = Arc::new(InMemory::new());
        let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
        let (mut ka, mut kb) = rings();
        let id = a.create("", PLAN);
        converge(&[&a, &b]).await;

        a.l().lock_note(&id, &mut ka).unwrap();
        b.edit(
            &id,
            "# Plan\n\nline one\n\nline two\n\nline three\n\nfrom the phone\n",
        );
        a.sync().await;
        let r = b.sync().await;
        assert_eq!(r.conflicts.len(), 1);
        a.sync().await;
        b.sync().await;
        // The locked version won (it reached the storage first) and the
        // phone's plain edit was kept as a copy: nothing was mixed. The copy
        // holds text of a note someone locked, so it stays on the phone, out
        // of sync, until it can be locked…
        let copy_title = format!("Plan (conflict – Phone – {})", today());
        let copy = b.by_title(&copy_title);
        assert!(!copy.locked && copy.held());
        assert!(b.body(&copy.id).ends_with("from the phone\n"));
        assert_eq!(a.l().len(), 1);
        for (key, bytes) in remote_objects(&store).await {
            let text = String::from_utf8_lossy(&bytes);
            assert!(
                !text.contains("from the phone"),
                "{key} has the copy's text"
            );
        }
        // …then it syncs like any locked note.
        assert_eq!(b.l().lock_held(&mut kb).unwrap().len(), 1);
        converge(&[&a, &b]).await;
        for (d, ring) in [(&a, &mut ka), (&b, &mut kb)] {
            assert_eq!(d.l().len(), 2);
            assert!(d.meta(&id).locked);
            assert_eq!(d.l().read_locked(&id, ring).unwrap().body, PLAN);
            let copy = d.by_title(&copy_title);
            assert!(copy.locked && !copy.held());
            assert!(
                d.l()
                    .read_locked(&copy.id, ring)
                    .unwrap()
                    .body
                    .ends_with("from the phone\n")
            );
            check_files(d, ring, &["from the phone"]);
        }

        // Only a pin change on the other side: the lock is kept, no conflict.
        b.l().set_pinned(&id, true).unwrap();
        a.l()
            .save_locked(&id, "# Plan\n\nchanged while locked\n", &mut ka)
            .unwrap();
        b.sync().await;
        let r = a.sync().await;
        assert!(r.conflicts.is_empty());
        converge(&[&a, &b]).await;
        assert!(b.meta(&id).locked && b.meta(&id).pinned);
        assert_eq!(
            b.l().read_locked(&id, &mut kb).unwrap().body,
            "# Plan\n\nchanged while locked\n"
        );
        let text = b.l().read_raw(&id).unwrap();
        assert!(!text.contains("changed while locked"));
        assert!(lock::parse_body(&note::parse(&text).body).is_ok());
    }
}

// ---------------------------------------------------------------------------
// Edit vs delete
// ---------------------------------------------------------------------------

async fn edit_vs_delete(delete_first: bool) {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let folder = a.l().create_folder("", "Work").unwrap();
    let id = a.create(&folder, PLAN);
    a.sync().await;
    b.sync().await;

    let edited = "# Plan\n\nline one\n\nline two\n\nline three, edited\n";
    if delete_first {
        a.l().trash(&id).unwrap();
        a.sync().await;
        b.edit(&id, edited);
        b.sync().await;
    } else {
        b.edit(&id, edited);
        b.sync().await;
        a.l().trash(&id).unwrap();
        a.sync().await;
    }
    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        let m = d.meta(&id);
        assert!(m.deleted.is_none(), "the edit wins over the delete");
        assert_eq!(m.path, "Work/Plan.md");
        assert_eq!(d.body(&id), edited);
        assert_eq!(d.files().len(), 1);
    }
}

#[tokio::test]
async fn edit_vs_delete_delete_synced_first() {
    edit_vs_delete(true).await;
}

#[tokio::test]
async fn edit_vs_delete_edit_synced_first() {
    edit_vs_delete(false).await;
}

#[tokio::test]
async fn trash_and_restore_sync_like_edits() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", "# Old\n\nstuff\n");
    converge(&[&a, &b]).await;
    a.l().trash(&id).unwrap();
    converge(&[&a, &b]).await;
    let m = b.meta(&id);
    assert!(m.deleted.is_some());
    assert_eq!(m.path, ".trash/Old.md");
    b.l().restore(&id).unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(a.meta(&id).path, "Old.md");
    assert!(a.meta(&id).deleted.is_none());
}

// ---------------------------------------------------------------------------
// Rename / move on one device, edit on the other
// ---------------------------------------------------------------------------

#[tokio::test]
async fn rename_and_move_on_one_device_edit_on_other() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", PLAN);
    converge(&[&a, &b]).await;

    // A renames (title line) and moves it into a folder; B edits the last line.
    a.edit(&id, "# Roadmap\n\nline one\n\nline two\n\nline three\n");
    a.l().move_note(&id, "Work").unwrap();
    b.edit(
        &id,
        "# Plan\n\nline one\n\nline two\n\nline three and more\n",
    );
    b.sync().await;
    a.sync().await;
    converge(&[&a, &b]).await;

    for d in [&a, &b] {
        let m = d.meta(&id);
        assert_eq!(m.path, "Work/Roadmap.md");
        assert_eq!(m.title, "Roadmap");
        assert_eq!(
            d.body(&id),
            "# Roadmap\n\nline one\n\nline two\n\nline three and more\n"
        );
        assert_eq!(d.files().len(), 1);
    }
    // The old remote file is gone; the bucket mirrors the notes folder.
    let objs = remote_objects(&store).await;
    assert!(objs.contains_key("Work/Roadmap.md"));
    assert!(!objs.contains_key("Plan.md"));
}

// ---------------------------------------------------------------------------
// New notes on both devices
// ---------------------------------------------------------------------------

#[tokio::test]
async fn new_notes_on_both_devices_including_same_title() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let a1 = a.create("", "# Ideas\n\nfrom the laptop\n");
    let a2 = a.create("", "# Laptop only\n");
    let b1 = b.create("", "# Ideas\n\nfrom the phone\n");
    let b2 = b.create("", "# Phone only\n");
    converge(&[&a, &b]).await;

    for d in [&a, &b] {
        assert_eq!(
            d.titles(),
            vec!["Ideas", "Ideas", "Laptop only", "Phone only"]
        );
        assert_eq!(d.body(&a1), "# Ideas\n\nfrom the laptop\n");
        assert_eq!(d.body(&b1), "# Ideas\n\nfrom the phone\n");
        assert_eq!(d.body(&a2), "# Laptop only\n");
        assert_eq!(d.body(&b2), "# Phone only\n");
        let mut paths: Vec<String> = d.files().into_keys().collect();
        paths.sort();
        assert_eq!(
            paths,
            vec!["Ideas 2.md", "Ideas.md", "Laptop only.md", "Phone only.md"]
        );
    }
    // Remote names are unique too.
    let objs = remote_objects(&store).await;
    assert!(objs.contains_key("Ideas.md") && objs.contains_key("Ideas 2.md"));
}

#[tokio::test]
async fn first_sync_with_existing_notes_on_both_sides() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let shared = a.create("", "# Shared\n\noriginal\n");
    a.create("", "# Only on A\n");
    a.sync().await;
    // B already has notes, including a diverged copy of `shared` (same id) that it never synced.
    let text = a
        .l()
        .read_raw(&shared)
        .unwrap()
        .replace("original", "changed on B");
    std::fs::create_dir_all(b.dir.path().join("notes")).unwrap();
    std::fs::write(b.dir.path().join("notes/Shared.md"), &text).unwrap();
    b.l().rescan().unwrap();
    b.create("", "# Only on B\n");
    converge(&[&a, &b]).await;

    let copy_title = format!("Shared (conflict – Phone – {})", today());
    for d in [&a, &b] {
        assert_eq!(
            d.titles(),
            vec![
                "Only on A".to_string(),
                "Only on B".into(),
                "Shared".into(),
                copy_title.clone()
            ]
        );
        assert_eq!(d.body(&shared), "# Shared\n\noriginal\n");
        assert_eq!(
            d.body(&d.by_title(&copy_title).id),
            format!("# {copy_title}\n\nchanged on B\n")
        );
    }
}

// ---------------------------------------------------------------------------
// Pins, folders, attachments
// ---------------------------------------------------------------------------

#[tokio::test]
async fn pin_change_syncs() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", "# Pin me\n");
    converge(&[&a, &b]).await;
    b.l().set_pinned(&id, true).unwrap();
    converge(&[&a, &b]).await;
    assert!(a.meta(&id).pinned);
    // Pin on one side + edit on the other merge.
    a.l().set_pinned(&id, false).unwrap();
    b.edit(&id, "# Pin me\n\nmore\n");
    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        assert!(!d.meta(&id).pinned);
        assert_eq!(d.body(&id), "# Pin me\n\nmore\n");
    }
}

#[tokio::test]
async fn folders_create_move_rename_delete_sync() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let garden = a.l().create_folder("", "Projects").unwrap();
    let garden = a.l().create_folder(&garden, "Garden").unwrap();
    let id = a.create("", "# Seeds\n");
    a.l().move_note(&id, "Work").unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(b.l().folders(), vec!["Projects", "Projects/Garden", "Work"]);
    assert!(
        b.dir.path().join("notes/Projects/Garden").is_dir(),
        "empty folder created"
    );
    assert_eq!(b.meta(&id).path, "Work/Seeds.md");

    // Rename a folder with a note in it, and delete the empty one.
    b.l().rename_folder("Work", "Job").unwrap();
    b.l().delete_folder(&garden).unwrap();
    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        assert_eq!(d.l().folders(), vec!["Job", "Projects"]);
        assert_eq!(d.meta(&id).path, "Job/Seeds.md");
        assert!(!d.dir.path().join("notes/Work").exists());
    }
    assert!(!remote_objects(&store).await.contains_key("Work/Seeds.md"));
}

fn colors(d: &Dev) -> Vec<(String, String)> {
    d.l().folder_colors().into_iter().collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[tokio::test]
async fn folder_colours_sync_and_follow_renames() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    a.create("Work", "# Plan\n");
    a.create("Home", "# Shopping\n");
    b.create("Ideas", "# Garden\n");
    a.l().set_folder_color("Work", Some("#E5484D")).unwrap();
    a.l().set_folder_color("Home", Some("#0090ff")).unwrap();
    b.l().set_folder_color("Ideas", Some("#30a46c")).unwrap();
    converge(&[&a, &b]).await;
    let all = pairs(&[
        ("Home", "#0090ff"),
        ("Ideas", "#30a46c"),
        ("Work", "#e5484d"),
    ]);
    assert_eq!(colors(&a), all);
    assert_eq!(colors(&b), all);
    assert_eq!(
        manifest_json(&store).await["folderColors"]["Work"],
        "#e5484d"
    );

    // A rename on one device and a new colour on the other both arrive.
    b.l().rename_folder("Work", "Job").unwrap();
    a.l().set_folder_color("Home", Some("#8e4ec6")).unwrap();
    a.l().set_folder_color("Ideas", None).unwrap();
    converge(&[&a, &b]).await;
    let all = pairs(&[("Home", "#8e4ec6"), ("Job", "#e5484d")]);
    assert_eq!(colors(&a), all);
    assert_eq!(colors(&b), all);

    // Colours go with a deleted folder.
    a.l().delete_folder("Home").unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(colors(&b), pairs(&[("Job", "#e5484d")]));

    // An older version (0.6.0) rewrote the index without colours, then a device
    // that only knows its own colour (just updated from 0.6.0) synced first:
    // nobody loses a colour.
    let mut m = manifest_json(&store).await;
    assert_eq!(
        m["folderColors"]["Home"],
        serde_json::Value::Null,
        "removal marked"
    );
    m.as_object_mut().unwrap().remove("folderColors");
    store
        .put_opts(
            &Path::from(".notter/manifest.json"),
            PutPayload::from(serde_json::to_vec(&m).unwrap()),
            PutOptions::default(),
        )
        .await
        .unwrap();
    let c = dev(&store, "Tablet");
    c.create("Travel", "# Rome\n");
    c.l().set_folder_color("Travel", Some("#0090ff")).unwrap();
    c.sync().await;
    converge(&[&a, &b, &c]).await;
    let all = pairs(&[("Job", "#e5484d"), ("Travel", "#0090ff")]);
    for d in [&a, &b, &c] {
        assert_eq!(colors(d), all);
    }
    assert_eq!(
        manifest_json(&store).await["folderColors"]["Job"],
        "#e5484d"
    );
}

fn hidden(d: &Dev) -> Vec<String> {
    d.l().hidden_folders().into_iter().collect()
}

#[tokio::test]
async fn hidden_folders_sync_and_follow_renames() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    a.create("Archive", "# Old plan\n");
    a.create("Work", "# Plan\n");
    a.l().set_folder_hidden("Archive", true).unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(hidden(&b), vec!["Archive"]);
    assert_eq!(
        manifest_json(&store).await["hiddenFolders"]["Archive"],
        true
    );

    // Shown again on one device, another hidden on the other: both arrive.
    b.l().set_folder_hidden("Archive", false).unwrap();
    a.l().set_folder_hidden("Work", true).unwrap();
    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        assert_eq!(hidden(d), vec!["Work"]);
    }
    assert_eq!(
        manifest_json(&store).await["hiddenFolders"]["Archive"],
        serde_json::Value::Null
    );

    // A renamed folder stays hidden, everywhere.
    b.l().rename_folder("Work", "Job").unwrap();
    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        assert_eq!(hidden(d), vec!["Job"]);
    }

    // An older version rewrote the index without the list: nothing is lost.
    let mut m = manifest_json(&store).await;
    m.as_object_mut().unwrap().remove("hiddenFolders");
    store
        .put_opts(
            &Path::from(".notter/manifest.json"),
            PutPayload::from(serde_json::to_vec(&m).unwrap()),
            PutOptions::default(),
        )
        .await
        .unwrap();
    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        assert_eq!(hidden(d), vec!["Job"]);
    }
}

#[tokio::test]
async fn folder_colours_sync_encrypted() {
    let store = Arc::new(InMemory::new());
    let [a, b] = ["Laptop", "Phone"].map(|name| {
        dev_with(
            BackendConfig::Memory(store.clone()),
            name,
            Some("correct horse battery"),
        )
    });
    a.create("Secret Folder", "# Plan\n");
    a.l()
        .set_folder_color("Secret Folder", Some("#d6409f"))
        .unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(colors(&b), pairs(&[("Secret Folder", "#d6409f")]));
    for (key, bytes) in remote_objects(&store).await {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !key.contains("Secret") && !text.contains("Secret") && !text.contains("d6409f"),
            "{key} leaks the folder or its colour"
        );
    }
}

#[tokio::test]
async fn attachments_sync_both_ways() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("Trips", "# Rome\n");
    let link = a.l().save_attachment(&id, b"PNG-ROME", "png").unwrap();
    a.edit(&id, &format!("# Rome\n\n![photo]({link})\n"));
    converge(&[&a, &b]).await;
    let names = b.l().list_attachments().unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(b.l().read_attachment(&names[0]).unwrap(), b"PNG-ROME");
    assert!(b.body(&id).contains(&link));

    let id2 = b.create("", "# Paris\n");
    b.l().save_attachment(&id2, b"PNG-PARIS", "png").unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(a.l().list_attachments().unwrap().len(), 2);
    assert_eq!(
        b.l().list_attachments().unwrap(),
        a.l().list_attachments().unwrap()
    );
    assert_eq!(
        manifest_json(&store).await["attachments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn linked_csv_is_searchable_after_one_sync() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("Work", "# Budget\n");
    let link = a
        .l()
        .save_attachment(&id, b"item,cost\nTelescope,899\n", "csv")
        .unwrap();
    a.edit(&id, &format!("# Budget\n\n[budget.csv]({link})\n"));
    a.sync().await;
    // One pass writes the note, then downloads the file it links.
    b.sync().await;
    let hits = b.l().search("telescope").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, id);
    assert_eq!(hits[0].snippet.as_deref(), Some("Telescope · 899"));
}

// ---------------------------------------------------------------------------
// Permanent deletion
// ---------------------------------------------------------------------------

#[tokio::test]
async fn purge_propagates_as_tombstone() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", "# Gone soon\n");
    let keep = a.create("", "# Keep\n");
    converge(&[&a, &b]).await;
    a.l().trash(&id).unwrap();
    converge(&[&a, &b]).await;
    assert!(b.meta(&id).deleted.is_some());

    a.l().purge(&id).unwrap();
    converge(&[&a, &b]).await;
    assert!(b.l().get(&id).is_none());
    assert!(b.l().get(&keep).is_some());
    assert!(!b.dir.path().join("notes/.trash/Gone soon.md").exists());
    let m = manifest_json(&store).await;
    assert_eq!(m["notes"][&id]["purged"], true);
    assert!(
        !remote_objects(&store)
            .await
            .contains_key(".trash/Gone soon.md")
    );
}

/// With end-to-end encryption the storage can't forge anything, but it can
/// serve an old index (and old note objects) again, say from its version
/// history. A note deleted for good must not come back from that.
#[tokio::test]
async fn an_old_index_served_again_doesnt_bring_back_erased_notes() {
    use object_store::ObjectStoreExt;
    let store = Arc::new(InMemory::new());
    let pass = Some("correct horse battery");
    let a = dev_with(BackendConfig::Memory(store.clone()), "Laptop", pass);
    let b = dev_with(BackendConfig::Memory(store.clone()), "Phone", pass);
    let gone = a.create("", "# Gone\n\nsecret plans\n");
    let keep = a.create("", "# Keep\n");
    converge(&[&a, &b]).await;
    let old = remote_objects(&store).await;

    a.l().trash(&gone).unwrap();
    converge(&[&a, &b]).await;
    a.l().purge(&gone).unwrap();
    converge(&[&a, &b]).await;
    assert!(b.l().get(&gone).is_none());
    a.edit(&keep, "# Keep\n\nnewer\n");
    converge(&[&a, &b]).await;

    // The storage serves the old index and note objects again.
    for (key, bytes) in &old {
        store
            .put(&Path::from(key.as_str()), bytes.clone().into())
            .await
            .unwrap();
    }
    for _ in 0..2 {
        for d in [&a, &b] {
            d.sync().await;
            assert!(d.l().get(&gone).is_none(), "came back");
            assert_eq!(d.body(&keep), "# Keep\n\nnewer\n");
        }
    }
    // The deletion was written back: a new device doesn't get the note either.
    let c = dev_with(BackendConfig::Memory(store.clone()), "Tablet", pass);
    c.sync().await;
    assert!(c.l().get(&gone).is_none());
    assert_eq!(c.body(&keep), "# Keep\n\nnewer\n");
}

#[tokio::test]
async fn purged_note_with_local_edits_is_reuploaded() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", "# Draft\n\nv1\n");
    converge(&[&a, &b]).await;
    a.l().trash(&id).unwrap();
    converge(&[&a, &b]).await;
    // B restores and edits it while A empties the trash.
    b.l().restore(&id).unwrap();
    b.edit(&id, "# Draft\n\nv2, still needed\n");
    a.l().purge(&id).unwrap();
    a.sync().await;
    converge(&[&b, &a]).await;
    for d in [&a, &b] {
        assert_eq!(d.body(&id), "# Draft\n\nv2, still needed\n");
        assert!(d.meta(&id).deleted.is_none());
    }
}

#[tokio::test]
async fn note_deleted_outside_the_app_goes_to_recently_deleted_elsewhere() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", "# Doomed\n\ntext\n");
    converge(&[&a, &b]).await;
    std::fs::remove_file(a.dir.path().join("notes/Doomed.md")).unwrap();
    a.sync().await;
    b.sync().await;
    a.sync().await;
    assert!(
        a.l().get(&id).is_none(),
        "not brought back where it was deleted"
    );
    let m = b.meta(&id);
    assert!(m.deleted.is_some());
    assert_eq!(b.body(&id), "# Doomed\n\ntext\n");
    // Nothing more happens on later syncs.
    let r = a.sync().await;
    assert_eq!((r.uploaded, r.downloaded), (0, 0));
}

// ---------------------------------------------------------------------------
// A device offline for a week
// ---------------------------------------------------------------------------

#[tokio::test]
async fn device_offline_for_a_week() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let ids: Vec<String> = (0..10)
        .map(|i| {
            a.create(
                if i % 2 == 0 { "" } else { "Work" },
                &format!("# Note {i}\n\nfirst\n\nmiddle\n\nlast\n"),
            )
        })
        .collect();
    converge(&[&a, &b]).await;

    // A keeps syncing all week.
    for (day, id) in ids.iter().enumerate().take(7) {
        a.edit(
            id,
            &format!("# Note {day}\n\nfirst (A day {day})\n\nmiddle\n\nlast\n"),
        );
        a.create("Diary", &format!("# Day {day}\n"));
        a.sync().await;
    }
    a.l().trash(&ids[7]).unwrap();
    a.l().set_pinned(&ids[8], true).unwrap();
    a.l().move_note(&ids[9], "Archive").unwrap();
    a.sync().await;

    // B, offline, edits too.
    b.edit(&ids[0], "# Note 0\n\nfirst\n\nmiddle\n\nlast (B)\n"); // merges with A's edit
    b.edit(&ids[7], "# Note 7\n\nfirst\n\nmiddle (B)\n\nlast\n"); // A trashed it: edit wins
    b.edit(&ids[9], "# Renamed nine\n\nfirst\n\nmiddle\n\nlast\n"); // A moved it
    b.l().trash(&ids[6]).unwrap(); // A edited it: edit wins
    let b_new = b.create("", "# Written offline\n");
    let r = b.sync().await;
    assert!(r.conflicts.is_empty(), "{r:?}");
    converge(&[&a, &b]).await;

    for d in [&a, &b] {
        assert_eq!(
            d.body(&ids[0]),
            "# Note 0\n\nfirst (A day 0)\n\nmiddle\n\nlast (B)\n"
        );
        assert_eq!(
            d.body(&ids[3]),
            "# Note 3\n\nfirst (A day 3)\n\nmiddle\n\nlast\n"
        );
        let m7 = d.meta(&ids[7]);
        assert!(m7.deleted.is_none());
        assert_eq!(m7.path, "Work/Note 7.md");
        assert_eq!(d.body(&ids[7]), "# Note 7\n\nfirst\n\nmiddle (B)\n\nlast\n");
        assert!(d.meta(&ids[8]).pinned);
        assert_eq!(d.meta(&ids[9]).path, "Archive/Renamed nine.md");
        let m6 = d.meta(&ids[6]);
        assert!(m6.deleted.is_none());
        assert_eq!(
            d.body(&ids[6]),
            "# Note 6\n\nfirst (A day 6)\n\nmiddle\n\nlast\n"
        );
        assert_eq!(d.body(&b_new), "# Written offline\n");
        assert_eq!(d.l().len(), 18);
        assert_eq!(d.files().len(), 18);
    }
}

// ---------------------------------------------------------------------------
// Interrupted syncs
// ---------------------------------------------------------------------------

#[tokio::test]
async fn interrupted_upload_converges_without_duplicates() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev_with(custom(&ts, true), "Laptop", None);
    let b = dev(&mem, "Phone");
    let ids: Vec<String> = (0..6)
        .map(|i| a.create("", &format!("# Note {i}\n")))
        .collect();
    let link = {
        let mut l = a.l();
        l.save_attachment(&ids[0], b"IMG", "png").unwrap()
    };
    a.edit(&ids[0], &format!("# Note 0\n\n![x]({link})\n"));

    // The connection drops after 3 uploads.
    ts.fail_after.store(ts.puts() + 3, Ordering::SeqCst);
    assert!(a.engine.sync(&a.lib).await.is_err());
    assert!(
        !remote_objects(&mem)
            .await
            .contains_key(".notter/manifest.json")
    );
    // It drops again, this time right before the manifest.
    ts.fail_after.store(usize::MAX, Ordering::SeqCst);
    ts.fail_manifest.store(true, Ordering::SeqCst);
    assert!(a.engine.sync(&a.lib).await.is_err());
    ts.fail_manifest.store(false, Ordering::SeqCst);

    converge(&[&a, &b]).await;
    assert_eq!(b.l().len(), 6);
    let objs = remote_objects(&mem).await;
    let notes: Vec<&String> = objs.keys().filter(|k| k.ends_with(".md")).collect();
    assert_eq!(
        notes.len(),
        6,
        "no duplicate files in the bucket: {notes:?}"
    );
    assert_eq!(
        manifest_json(&mem).await["notes"]
            .as_object()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(b.l().list_attachments().unwrap().len(), 1);
}

#[tokio::test]
async fn interrupted_conflict_resolution_converges_without_duplicates() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev(&mem, "Laptop");
    let b = dev_with(custom(&ts, true), "Phone", None);
    let id = a.create("", PLAN);
    let other = a.create("", "# Other\n\none\n\ntwo\n\nthree\n");
    converge(&[&a, &b]).await;

    a.edit(&id, "# Plan\n\nline one\n\nline two (A)\n\nline three\n");
    a.edit(&other, "# Other\n\nONE\n\ntwo\n\nthree\n");
    a.sync().await;
    b.edit(&id, "# Plan\n\nline one\n\nline two (B)\n\nline three\n");
    b.edit(&other, "# Other\n\none\n\ntwo\n\nTHREE\n");
    b.create("", "# New on B\n");

    // B downloads, merges, makes the conflict copy, uploads... and the manifest write fails.
    ts.fail_manifest.store(true, Ordering::SeqCst);
    assert!(b.engine.sync(&b.lib).await.is_err());
    ts.fail_manifest.store(false, Ordering::SeqCst);

    // Then B "crashes" after writing the manifest but before saving its state.
    let state = b.dir.path().join("state");
    let saved = b.dir.path().join("state-before");
    copy_dir(&state, &saved);
    b.sync().await;
    std::fs::remove_dir_all(&state).unwrap();
    std::fs::rename(&saved, &state).unwrap();

    converge(&[&a, &b]).await;
    let copy_title = format!("Plan (conflict – Phone – {})", today());
    for d in [&a, &b] {
        assert_eq!(
            d.titles(),
            vec![
                "New on B".to_string(),
                "Other".into(),
                "Plan".into(),
                copy_title.clone()
            ]
        );
        assert_eq!(
            d.body(&id),
            "# Plan\n\nline one\n\nline two (A)\n\nline three\n"
        );
        assert_eq!(d.body(&other), "# Other\n\nONE\n\ntwo\n\nTHREE\n");
        assert_eq!(d.files().len(), 4);
    }
    let objs = remote_objects(&mem).await;
    assert_eq!(
        objs.keys().filter(|k| k.ends_with(".md")).count(),
        4,
        "{:?}",
        objs.keys()
    );
}

fn copy_dir(from: &FsPath, to: &FsPath) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

// ---------------------------------------------------------------------------
// Backends without conditional writes: lost manifest updates heal
// ---------------------------------------------------------------------------

#[tokio::test]
async fn lost_manifest_update_self_heals_without_conditional_writes() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let (a, b) = (
        dev_with(custom(&ts, false), "Laptop", None),
        dev_with(custom(&ts, false), "Phone", None),
    );
    let id = a.create("", PLAN);
    converge(&[&a, &b]).await;

    let manifest_path = Path::from(".notter/manifest.json");
    let old = mem
        .get_opts(&manifest_path, GetOptions::default())
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    a.edit(&id, "# Plan\n\nline ONE\n\nline two\n\nline three\n");
    let new_a = a.create("", "# From A\n");
    a.sync().await;
    // B, which read the old manifest, overwrites A's update.
    mem.put_opts(
        &manifest_path,
        PutPayload::from(old),
        PutMode::Overwrite.into(),
    )
    .await
    .unwrap();
    let new_b = b.create("", "# From B\n");
    b.sync().await;

    converge(&[&a, &b]).await;
    for d in [&a, &b] {
        assert_eq!(
            d.body(&id),
            "# Plan\n\nline ONE\n\nline two\n\nline three\n"
        );
        assert_eq!(d.body(&new_a), "# From A\n");
        assert_eq!(d.body(&new_b), "# From B\n");
    }
}

#[tokio::test]
async fn concurrent_writes_on_storage_without_conditional_writes_keep_both() {
    // Two devices edit the same note and both "win" a race on WebDAV-like storage:
    // B's manifest (written without seeing A's) replaces A's.
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let (a, b) = (
        dev_with(custom(&ts, false), "Laptop", None),
        dev_with(custom(&ts, false), "Phone", None),
    );
    let id = a.create("", PLAN);
    converge(&[&a, &b]).await;

    let manifest_path = Path::from(".notter/manifest.json");
    let old = mem
        .get_opts(&manifest_path, GetOptions::default())
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    a.edit(&id, "# Plan\n\nline one\n\nline two (A)\n\nline three\n");
    a.sync().await;
    // B syncs against the old manifest (as if it read it before A wrote).
    mem.put_opts(
        &manifest_path,
        PutPayload::from(old),
        PutMode::Overwrite.into(),
    )
    .await
    .unwrap();
    b.edit(&id, "# Plan\n\nline one\n\nline two\n\nline three (B)\n");
    b.sync().await;

    converge(&[&a, &b]).await;
    // Neither edit is lost (here as a conflict copy, since the versions were siblings).
    let all: String = a.texts().values().cloned().collect();
    assert!(all.contains("line two (A)"), "{all}");
    assert!(all.contains("line three (B)"), "{all}");
}

// ---------------------------------------------------------------------------
// Encryption
// ---------------------------------------------------------------------------

#[tokio::test]
async fn encrypted_round_trip_leaks_no_titles() {
    let store = Arc::new(InMemory::new());
    let a = dev_with(
        BackendConfig::Memory(store.clone()),
        "Laptop",
        Some("correct horse battery"),
    );
    let b = dev_with(
        BackendConfig::Memory(store.clone()),
        "Phone",
        Some("correct horse battery"),
    );
    let id = a.create("Secret Folder", "# Surprise party\n\nfor Alice\n");
    let link = a.l().save_attachment(&id, b"PHOTO-BYTES", "jpg").unwrap();
    a.edit(
        &id,
        &format!("# Surprise party\n\nfor Alice\n\n![p]({link})\n"),
    );
    converge(&[&a, &b]).await;
    assert_eq!(b.body(&id), a.body(&id));
    assert_eq!(b.meta(&id).path, "Secret Folder/Surprise party.md");
    assert_eq!(b.l().list_attachments().unwrap().len(), 1);

    // Edits and merges work the same.
    a.edit(
        &id,
        &format!("# Surprise party\n\nfor Alice and Bob\n\n![p]({link})\n"),
    );
    b.l().set_pinned(&id, true).unwrap();
    converge(&[&a, &b]).await;
    assert!(a.meta(&id).pinned);
    assert!(b.body(&id).contains("Alice and Bob"));

    let objs = remote_objects(&store).await;
    assert!(objs.contains_key(".notter/crypto.json"));
    assert!(objs.contains_key(".notter/manifest.enc"));
    assert!(!objs.contains_key(".notter/manifest.json"));
    for (key, bytes) in &objs {
        assert!(key.starts_with(".notter/"), "{key}");
        for secret in ["Surprise", "Alice", "Secret Folder", ".jpg", "PHOTO-BYTES"] {
            assert!(!key.contains(secret), "{key}");
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "{key} leaks {secret}"
            );
        }
    }
}

/// A note whose id the storage can't take as a name (from an older version,
/// or another program) is left out; it doesn't stop the other notes syncing.
#[tokio::test]
async fn encrypted_sync_skips_a_note_id_the_storage_cant_take() {
    let store = Arc::new(InMemory::new());
    let pass = Some("correct horse battery");
    let a = dev_with(BackendConfig::Memory(store.clone()), "Laptop", pass);
    let b = dev_with(BackendConfig::Memory(store.clone()), "Phone", pass);
    let good = a.create("", "# Good\n");
    // Written past the scan (which would give it a new id).
    a.l()
        .write_raw("Bad.md", "---\nid: ..\n---\n# Bad\n")
        .unwrap();
    let r = a.sync().await;
    assert!(r.skipped >= 1);
    assert_eq!(r.left_out, vec!["Bad.md".to_string()]);
    b.sync().await;
    assert_eq!(b.titles(), vec!["Good"]);
    assert_eq!(b.body(&good), "# Good\n");
}

/// Plain storage: a folder or attachment whose name has a control character
/// (possible on Linux and macOS). The note goes into the cleaned folder name
/// elsewhere, the attachment is left out, and nothing stops the sync.
#[cfg(unix)]
#[tokio::test]
async fn names_with_control_characters_dont_stop_sync() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let root = a.dir.path().join("notes");
    std::fs::create_dir_all(root.join("a\tb")).unwrap();
    std::fs::write(root.join("a\tb/Plan.md"), "# Plan\n\nhello\n").unwrap();
    std::fs::create_dir_all(root.join("_attachments")).unwrap();
    std::fs::write(root.join("_attachments/x\u{1}y.png"), b"PNG").unwrap();
    std::fs::write(root.join("_attachments/ok.png"), b"PNG").unwrap();
    let r = a.sync().await;
    assert_eq!(r.left_out, vec!["_attachments/x\u{1}y.png".to_string()]);
    b.sync().await;
    let plan = b.by_title("Plan");
    assert_eq!(plan.path, "a b/Plan.md");
    assert_eq!(
        b.l().list_attachments().unwrap(),
        vec!["ok.png".to_string()]
    );
    // Settled: nothing is sent again, and edits still go both ways.
    assert_eq!(a.sync().await.uploaded, 0);
    b.edit(&plan.id, "# Plan\n\nhello again\n");
    b.sync().await;
    a.sync().await;
    assert_eq!(a.body(&plan.id), "# Plan\n\nhello again\n");
    converge(&[&a, &b]).await;
}

#[tokio::test]
async fn wrong_or_missing_passphrase_is_a_clear_error() {
    let store = Arc::new(InMemory::new());
    let a = dev_with(
        BackendConfig::Memory(store.clone()),
        "Laptop",
        Some("the right passphrase"),
    );
    a.create("", "# Hi\n");
    a.sync().await;

    let wrong = dev_with(BackendConfig::Memory(store.clone()), "Phone", Some("wrong"));
    match wrong.engine.sync(&wrong.lib).await {
        Err(Error::Auth(msg)) => assert!(msg.contains("passphrase"), "{msg}"),
        other => panic!("expected Auth error, got {other:?}"),
    }
    // The same answer again (without running the slow key derivation again).
    match wrong.engine.sync(&wrong.lib).await {
        Err(Error::Auth(msg)) => assert!(msg.contains("passphrase"), "{msg}"),
        other => panic!("expected Auth error, got {other:?}"),
    }
    assert!(matches!(
        wrong.engine.test_connection().await,
        Err(Error::Auth(_))
    ));

    let none = dev(&store, "Tablet");
    match none.engine.sync(&none.lib).await {
        Err(Error::Auth(msg)) => assert!(msg.contains("encrypted"), "{msg}"),
        other => panic!("expected Auth error, got {other:?}"),
    }

    // Turning encryption on for a bucket that already has plain notes is refused.
    let plain = Arc::new(InMemory::new());
    let p = dev(&plain, "Laptop");
    p.create("", "# Plain\n");
    p.sync().await;
    let e = dev_with(
        BackendConfig::Memory(plain.clone()),
        "Phone",
        Some("a long enough passphrase"),
    );
    match e.engine.sync(&e.lib).await {
        Err(Error::Invalid(msg)) => assert!(msg.contains("unencrypted"), "{msg}"),
        other => panic!("expected Invalid error, got {other:?}"),
    }
    assert!(matches!(
        e.engine.test_connection().await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn new_encrypted_storage_needs_a_12_character_passphrase() {
    let store = Arc::new(InMemory::new());
    let short = dev_with(
        BackendConfig::Memory(store.clone()),
        "Laptop",
        Some("elevenchars"),
    );
    short.create("", "# Hi\n");
    for r in [
        short.engine.test_connection().await,
        short.engine.check_new_passphrase().await,
        short.engine.sync(&short.lib).await.map(|_| ()),
    ] {
        match r {
            Err(Error::Invalid(msg)) => assert!(msg.contains("12 characters"), "{msg}"),
            other => panic!("expected the 12-character rule, got {other:?}"),
        }
    }
    assert!(
        remote_objects(&store).await.is_empty(),
        "nothing was set up with it"
    );

    // Twelve characters (letters, spaces, anything) are enough.
    let ok = dev_with(
        BackendConfig::Memory(store.clone()),
        "Phone",
        Some("twelve chars"),
    );
    ok.engine.check_new_passphrase().await.unwrap();
    ok.engine.test_connection().await.unwrap();
    ok.create("", "# Hello\n");
    ok.sync().await;
    assert!(
        remote_objects(&store)
            .await
            .contains_key(".notter/crypto.json")
    );
}

// ---------------------------------------------------------------------------
// Idle syncs, connection test, remote layout
// ---------------------------------------------------------------------------

#[tokio::test]
async fn repeated_sync_without_changes_uploads_nothing() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let (a, b) = (
        dev_with(custom(&ts, true), "Laptop", None),
        dev_with(custom(&ts, true), "Phone", None),
    );
    let id = a.create("Work", "# One\n");
    a.create("", "# Two\n");
    a.l().create_folder("", "Empty").unwrap();
    let link = a.l().save_attachment(&id, b"X", "png").unwrap();
    a.edit(&id, &format!("# One\n\n![x]({link})\n"));
    a.l().trash(&id).unwrap();
    converge(&[&a, &b]).await;

    let before = ts.puts();
    for d in [&a, &b, &a, &b] {
        let r = d.sync().await;
        assert_eq!(r.uploaded, 0);
        assert_eq!(r.downloaded, 0);
        assert!(r.changes.is_empty(), "{r:?}");
    }
    assert_eq!(ts.puts(), before, "no writes at all");
}

#[tokio::test]
async fn plain_layout_mirrors_the_notes_folder() {
    let store = Arc::new(InMemory::new());
    let a = dev(&store, "Laptop");
    let id = a.create("Work", "# Plan\n\nhello\n");
    let gone = a.create("", "# Old\n");
    a.l().trash(&gone).unwrap();
    a.sync().await;
    assert!(a.engine.test_connection().await.is_ok());
    let objs = remote_objects(&store).await;
    let keys: Vec<&str> = objs.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![".notter/manifest.json", ".trash/Old.md", "Work/Plan.md"]
    );
    assert_eq!(
        objs["Work/Plan.md"],
        a.l().read_raw(&id).unwrap().into_bytes()
    );
    let m = manifest_json(&store).await;
    assert_eq!(m["version"], 1);
    assert_eq!(m["notes"][&id]["path"], "Work/Plan.md");
    assert_eq!(m["notes"][&id]["hash"], a.meta(&id).hash);
    assert_eq!(m["notes"][&id]["device"], "Laptop");
    assert_eq!(m["notes"][&gone]["deleted"], true);
    assert_eq!(m["folders"], serde_json::json!(["Work"]));
    // The remote copy is plain Markdown with the front matter.
    let text = String::from_utf8(objs["Work/Plan.md"].clone()).unwrap();
    assert_eq!(note::parse(&text).body, "# Plan\n\nhello\n");
}

// ---------------------------------------------------------------------------
// WebDAV against a real (local) server
// ---------------------------------------------------------------------------

async fn start_webdav(user: &'static str, pass: &'static str) -> String {
    use base64::Engine;
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;

    let dav = dav_server::DavHandler::builder()
        .filesystem(dav_server::memfs::MemFs::new())
        .locksystem(dav_server::fakels::FakeLs::new())
        .build_handler();
    let expected = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let dav = dav.clone();
            let expected = expected.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                    let dav = dav.clone();
                    let ok = req
                        .headers()
                        .get(hyper::header::AUTHORIZATION)
                        .is_some_and(|v| v.as_bytes() == expected.as_bytes());
                    async move {
                        if !ok {
                            let mut res = hyper::Response::new(dav_server::body::Body::from(
                                "login required",
                            ));
                            *res.status_mut() = hyper::StatusCode::UNAUTHORIZED;
                            return Ok::<_, std::convert::Infallible>(res);
                        }
                        Ok(dav.handle(req).await)
                    }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), svc)
                    .await;
            });
        }
    });
    format!("http://{addr}/notter")
}

#[tokio::test]
async fn webdav_sync_round_trip() {
    let url = start_webdav("alice", "s3cret").await;
    let webdav = |user: &str, pass: &str| BackendConfig::WebDav {
        url: url.clone(),
        username: user.into(),
        password: pass.into(),
    };
    let a = dev_with(webdav("alice", "s3cret"), "Laptop", None);
    let b = dev_with(webdav("alice", "s3cret"), "Phone", None);

    // The base folder doesn't exist yet: the first upload creates it.
    let id = a.create("Work", "# Plan\n\nline one\n\nline two\n\nline three\n");
    let link = a.l().save_attachment(&id, b"PNG", "png").unwrap();
    a.edit(
        &id,
        &format!("# Plan\n\nline one\n\nline two\n\nline three\n\n![i]({link})\n"),
    );
    a.sync().await;
    a.engine.test_connection().await.expect("connection test");
    b.sync().await;
    assert_eq!(b.body(&id), a.body(&id));
    assert_eq!(b.l().list_attachments().unwrap().len(), 1);

    // Edits on both, a rename and a delete all go through WebDAV too.
    a.edit(
        &id,
        &format!("# Plan\n\nline ONE\n\nline two\n\nline three\n\n![i]({link})\n"),
    );
    b.edit(
        &id,
        &format!("# Plan\n\nline one\n\nline two\n\nline THREE\n\n![i]({link})\n"),
    );
    let gone = b.create("", "# Temporary\n");
    converge(&[&a, &b]).await;
    b.l().trash(&gone).unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(
        a.body(&id),
        format!("# Plan\n\nline ONE\n\nline two\n\nline THREE\n\n![i]({link})\n")
    );
    assert!(a.meta(&gone).deleted.is_some());
    let r = a.sync().await;
    assert_eq!(r.uploaded, 0);

    // Wrong password: a clear auth error.
    let bad = dev_with(webdav("alice", "nope"), "Tablet", None);
    assert!(matches!(
        bad.engine.test_connection().await,
        Err(Error::Auth(_))
    ));
    assert!(matches!(
        bad.engine.sync(&bad.lib).await,
        Err(Error::Auth(_))
    ));
}

#[tokio::test]
async fn offline_is_reported_as_offline() {
    // Nothing listens on this port.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let d = dev_with(
        BackendConfig::WebDav {
            url: format!("http://127.0.0.1:{port}/dav"),
            username: "u".into(),
            password: "p".into(),
        },
        "Laptop",
        None,
    );
    match d.engine.test_connection().await {
        Err(Error::Offline(_)) => {}
        other => panic!("expected Offline, got {other:?}"),
    }
    d.create("", "# Still saved locally\n");
    assert!(matches!(
        d.engine.sync(&d.lib).await,
        Err(Error::Offline(_))
    ));
    assert_eq!(d.l().len(), 1);

    // Same for S3 (R2-style settings pointing at a dead endpoint).
    let s3 = dev_with(
        BackendConfig::S3 {
            endpoint: format!("http://127.0.0.1:{port}"),
            bucket: "notes".into(),
            region: "auto".into(),
            access_key: "key".into(),
            secret_key: "secret".into(),
            prefix: "notter".into(),
        },
        "Laptop",
        None,
    );
    match s3.engine.test_connection().await {
        Err(Error::Offline(_)) => {}
        other => panic!("expected Offline, got {other:?}"),
    }
}

#[tokio::test]
async fn broken_tls_is_an_error_not_offline() {
    // A server that answers HTTPS with plain text: the TLS handshake fails.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        while let Ok((mut s, _)) = listener.accept().await {
            let _ = s
                .write_all(b"HTTP/1.1 400 Bad Request\r\n\r\nnot tls")
                .await;
        }
    });
    let d = dev_with(
        BackendConfig::S3 {
            endpoint: format!("https://127.0.0.1:{port}"),
            bucket: "notes".into(),
            region: "auto".into(),
            access_key: "key".into(),
            secret_key: "secret".into(),
            prefix: String::new(),
        },
        "Laptop",
        None,
    );
    match d.engine.test_connection().await {
        Err(Error::Remote(msg)) => assert!(msg.contains("Secure connection"), "{msg}"),
        other => panic!("expected a TLS error, got {other:?}"),
    }
}

#[tokio::test]
async fn switching_to_another_notes_folder_deletes_nothing() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", "# Keep me\n");
    converge(&[&a, &b]).await;
    // A is pointed at a new, empty notes folder but keeps its sync state.
    let other = Mutex::new(Library::open_in_memory(a.dir.path().join("other-notes")).unwrap());
    a.engine.sync(&other).await.unwrap();
    assert_eq!(other.lock().unwrap().get(&id).unwrap().title, "Keep me");
    b.sync().await;
    assert!(
        b.meta(&id).deleted.is_none(),
        "not moved to Recently Deleted"
    );
    assert_eq!(b.l().len(), 1);
}

#[tokio::test]
async fn local_folder_backend_and_lots_of_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let backend = BackendConfig::Local(tmp.path().join("bucket"));
    let (a, b) = (
        dev_with(backend.clone(), "Laptop", None),
        dev_with(backend, "Phone", None),
    );
    for i in 0..120 {
        a.create(
            if i % 3 == 0 { "Work" } else { "" },
            &format!("# Note {i}\n\nbody {i}\n"),
        );
    }
    converge(&[&a, &b]).await;
    assert_eq!(b.l().len(), 120);
    assert!(tmp.path().join("bucket/Work/Note 0.md").is_file());
    assert_eq!(b.files(), a.files());
}

// ---------------------------------------------------------------------------
// Version history
// ---------------------------------------------------------------------------

#[tokio::test]
async fn sync_keeps_the_text_it_replaces_in_history() {
    use notter_core::HistoryStore;
    use notter_core::history::Reason;

    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", PLAN);
    let gone = a.create("", "# Old list\n\n- tea\n");
    converge(&[&a, &b]).await;

    // Edited on both devices; B's edit isn't in its history yet (history is
    // turned on afterwards), so only sync can keep it.
    a.edit(&id, "# Plan\n\nline ONE\n\nline two\n\nline three\n");
    let local = "# Plan\n\nline one\n\nline two\n\nline THREE\n";
    b.edit(&id, local);
    b.l()
        .set_history(Some(HistoryStore::open_in_memory().unwrap()));
    a.sync().await;
    assert_eq!(b.sync().await.merged, 1);
    let merged = "# Plan\n\nline ONE\n\nline two\n\nline THREE\n";
    assert_eq!(b.body(&id), merged);
    {
        let l = b.l();
        let v = l.versions(&id).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].reason, Reason::Sync);
        assert!(!v[0].current);
        assert_eq!(l.read_version(&id, v[0].ts).unwrap().body, local);
    }

    // A plain download (no local edit) keeps the text it replaced too.
    a.sync().await;
    a.edit(&id, "# Plan\n\nrewritten on the laptop\n");
    a.sync().await;
    assert_eq!(b.sync().await.downloaded, 1);
    {
        let l = b.l();
        let v = l.versions(&id).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(l.read_version(&id, v[0].ts).unwrap().body, merged);
    }

    // B can restore its own text; the restore syncs like an edit.
    let ts = b.l().versions(&id).unwrap()[1].ts;
    b.l().restore_version(&id, ts).unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(a.body(&id), local);

    // Deleted permanently on the laptop: the phone keeps the last text.
    a.l().trash(&gone).unwrap();
    converge(&[&a, &b]).await;
    a.l().purge(&gone).unwrap();
    converge(&[&a, &b]).await;
    assert!(b.l().get(&gone).is_none());
    let d = b.l().deleted_notes_with_history().unwrap();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].id, gone);
    assert_eq!(d[0].title, "Old list");
}

// ---------------------------------------------------------------------------
// Safety (0.6): old copies, mass deletions, oversized answers, damaged state
// ---------------------------------------------------------------------------

const PASS: Option<&str> = Some("correct horse battery");

async fn get_bytes(store: &InMemory, key: &str) -> Vec<u8> {
    store
        .get_opts(&Path::from(key), GetOptions::default())
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap()
        .to_vec()
}

async fn put_bytes(store: &InMemory, key: &str, bytes: Vec<u8>) {
    store
        .put_opts(
            &Path::from(key),
            PutPayload::from(bytes),
            PutMode::Overwrite.into(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn encrypted_storage_refuses_an_old_copy_of_a_note() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev_with(custom(&ts, true), "Laptop", PASS);
    let b = dev_with(custom(&ts, true), "Phone", PASS);
    let id = a.create("", "# Bank\n\nhint: old\n");
    converge(&[&a, &b]).await;
    let key = format!(".notter/e/{id}");
    let old = get_bytes(&mem, &key).await;

    a.edit(&id, "# Bank\n\nhint: new\n");
    a.sync().await;
    // The storage keeps the old copy and serves it again, dated long ago.
    put_bytes(&mem, &key, old).await;
    ts.backdate.store(true, Ordering::SeqCst);

    // A device that is behind and a new one both refuse it.
    let c = dev_with(custom(&ts, true), "Tablet", PASS);
    for d in [&b, &c] {
        let r = d.sync().await;
        assert!(r.skipped >= 1, "{r:?}");
    }
    assert_eq!(b.body(&id), "# Bank\n\nhint: old\n", "nothing changed");
    assert!(c.l().get(&id).is_none(), "the old text never arrives");
    // The laptop keeps its version: not rolled back, no conflict copy.
    for _ in 0..2 {
        a.sync().await;
        b.sync().await;
    }
    assert_eq!(a.body(&id), "# Bank\n\nhint: new\n");
    assert_eq!(a.l().len(), 1);

    // Once the storage has the real object again, everyone gets it.
    a.edit(&id, "# Bank\n\nhint: newest\n");
    converge(&[&a, &b, &c]).await;
    for d in [&a, &b, &c] {
        assert_eq!(d.body(&id), "# Bank\n\nhint: newest\n");
        assert_eq!(d.l().len(), 1);
    }
}

#[tokio::test]
async fn encrypted_upload_whose_index_update_was_lost_still_arrives() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev_with(custom(&ts, true), "Laptop", PASS);
    let b = dev_with(custom(&ts, true), "Phone", PASS);
    let id = a.create("", "# Trip\n\nday one\n");
    converge(&[&a, &b]).await;

    // The laptop uploads its edit, but the index update never happens.
    a.edit(&id, "# Trip\n\nday one\n\nday two\n");
    ts.fail_manifest.store(true, Ordering::SeqCst);
    assert!(a.engine.sync(&a.lib).await.is_err());
    ts.fail_manifest.store(false, Ordering::SeqCst);

    // A new device needs the note: right away it waits (the laptop may just
    // be finishing its sync) ...
    let c = dev_with(custom(&ts, true), "Tablet", PASS);
    let r = c.sync().await;
    assert!(r.skipped >= 1);
    assert!(c.l().get(&id).is_none());
    // ... later it takes the newer version, because the object itself says
    // it's newer than the index.
    ts.backdate.store(true, Ordering::SeqCst);
    c.sync().await;
    assert_eq!(c.body(&id), "# Trip\n\nday one\n\nday two\n");
    // That fixes the index, so the phone gets it too.
    b.sync().await;
    assert_eq!(b.body(&id), "# Trip\n\nday one\n\nday two\n");

    // When the laptop comes back, nothing is duplicated.
    converge(&[&a, &b, &c]).await;
    for d in [&a, &b, &c] {
        assert_eq!(d.l().len(), 1);
        assert_eq!(d.body(&id), "# Trip\n\nday one\n\nday two\n");
    }
}

#[tokio::test]
async fn forged_index_deleting_everything_asks_and_keep_my_notes_keeps_them() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let ids: Vec<String> = (0..20)
        .map(|i| a.create("", &format!("# Note {i}\n\ntext {i}\n")))
        .collect();
    converge(&[&a, &b]).await;

    // Someone with access to the storage marks every note "deleted for good".
    let mut m = manifest_json(&store).await;
    for e in m["notes"].as_object_mut().unwrap().values_mut() {
        e["purged"] = true.into();
        e["deleted"] = true.into();
        e["vv"]["intruder"] = 7.into();
    }
    put_bytes(
        &store,
        ".notter/manifest.json",
        serde_json::to_vec(&m).unwrap(),
    )
    .await;

    // The phone deletes nothing and asks; its other changes still sync.
    let fresh = b.create("", "# Written meanwhile\n");
    let r = b.sync().await;
    let q = r.question.clone().expect("asks first");
    assert_eq!((q.count, q.from_here), (20, 0));
    assert_eq!(q.devices, vec!["Laptop".to_string()]);
    assert_eq!(q.titles.len(), 5);
    assert_eq!(b.l().len(), 21);
    for id in &ids {
        assert!(b.meta(id).deleted.is_none());
    }
    assert!(manifest_json(&store).await["notes"][&fresh].is_object());
    // Syncing again (every minute) asks the same question and deletes nothing.
    let again = b.sync().await;
    assert_eq!(again.question.map(|q| q.token), Some(q.token.clone()));
    assert_eq!(b.l().len(), 21);
    // The laptop is asked too (and gets the phone's new note).
    assert!(a.sync().await.question.is_some());
    assert_eq!(a.l().len(), 21);
    assert!(ids.iter().all(|id| a.meta(id).deleted.is_none()));

    // A stale answer does nothing.
    assert!(!b.engine.answer_deletions("not the question", false));
    // "Keep my notes".
    assert!(b.engine.answer_deletions(&q.token, false));
    let r = b.sync().await;
    assert!(r.question.is_none(), "{r:?}");
    let m = manifest_json(&store).await;
    for id in &ids {
        assert_eq!(m["notes"][id]["purged"], false, "back in the storage");
        assert_eq!(m["notes"][id]["deleted"], false);
    }
    // The laptop's question goes away, and a new device gets every note.
    let r = a.sync().await;
    assert!(r.question.is_none(), "{r:?}");
    converge(&[&a, &b]).await;
    assert_eq!(a.l().len(), 21);
    let c = dev(&store, "Tablet");
    c.sync().await;
    assert_eq!(c.texts(), a.texts());
}

#[tokio::test]
async fn delete_them_moves_the_notes_to_recently_deleted() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let ids: Vec<String> = (0..20)
        .map(|i| a.create("Work", &format!("# Note {i}\n")))
        .collect();
    converge(&[&a, &b]).await;
    // A big clean-up on the laptop (it doesn't ask there: it was done there).
    for id in &ids[..15] {
        a.l().trash(id).unwrap();
    }
    assert!(a.sync().await.question.is_none());

    let q = b.sync().await.question.expect("asks");
    assert_eq!(q.count, 15);
    assert_eq!(
        q.titles,
        vec!["Note 0", "Note 1", "Note 10", "Note 11", "Note 12"]
    );
    assert!(b.meta(&ids[0]).deleted.is_none());
    assert!(b.engine.answer_deletions(&q.token, true));
    let r = b.sync().await;
    assert!(r.question.is_none());
    for id in &ids[..15] {
        assert!(b.meta(id).deleted.is_some(), "in Recently Deleted");
    }
    converge(&[&a, &b]).await;
    assert!(a.sync().await.question.is_none());
}

#[tokio::test]
async fn a_few_deletions_never_ask() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    // 10 of 12 is a lot, but 10 or fewer notes never ask.
    let ids: Vec<String> = (0..12)
        .map(|i| a.create("", &format!("# Note {i}\n")))
        .collect();
    converge(&[&a, &b]).await;
    for id in &ids[..10] {
        a.l().trash(id).unwrap();
    }
    a.sync().await;
    assert!(b.sync().await.question.is_none());
    assert!(b.meta(&ids[9]).deleted.is_some());
    // 11 of 50 (less than a quarter) doesn't ask either.
    let more: Vec<String> = (0..48)
        .map(|i| a.create("", &format!("# More {i}\n")))
        .collect();
    converge(&[&a, &b]).await;
    for id in &more[..11] {
        a.l().trash(id).unwrap();
    }
    a.sync().await;
    assert!(b.sync().await.question.is_none());
    assert!(b.meta(&more[10]).deleted.is_some());
}

#[tokio::test]
async fn note_erased_elsewhere_while_in_use_here_goes_to_recently_deleted() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("Work", "# Ideas\n\nkeep this\n");
    let other = a.create("", "# Other\n");
    converge(&[&a, &b]).await;
    // The laptop deletes it, then deletes it for good, while the phone is offline.
    a.l().trash(&id).unwrap();
    a.sync().await;
    a.l().purge(&id).unwrap();
    a.sync().await;
    assert_eq!(manifest_json(&store).await["notes"][&id]["purged"], true);

    b.sync().await;
    let m = b.meta(&id);
    assert!(m.deleted.is_some(), "moved to Recently Deleted, not erased");
    assert_eq!(b.body(&id), "# Ideas\n\nkeep this\n");
    // It stays there quietly: not sent back to the laptop.
    for _ in 0..2 {
        let r = b.sync().await;
        assert_eq!((r.uploaded, r.downloaded), (0, 0), "{r:?}");
        a.sync().await;
    }
    assert!(a.l().get(&id).is_none());
    assert_eq!(manifest_json(&store).await["notes"][&id]["purged"], true);

    // Restored on the phone: it comes back everywhere.
    b.l().restore(&id).unwrap();
    converge(&[&a, &b]).await;
    assert_eq!(a.body(&id), "# Ideas\n\nkeep this\n");
    assert_eq!(a.meta(&id).path, "Work/Ideas.md");
    assert!(a.l().get(&other).is_some());

    // Emptying Recently Deleted on the phone after another such deletion
    // erases it for good, quietly.
    a.l().trash(&id).unwrap();
    a.sync().await;
    a.l().purge(&id).unwrap();
    a.sync().await;
    b.sync().await;
    assert!(b.meta(&id).deleted.is_some());
    b.l().purge(&id).unwrap();
    converge(&[&a, &b]).await;
    assert!(b.l().get(&id).is_none());
    assert!(a.l().get(&id).is_none());
}

#[tokio::test]
async fn files_vanishing_from_the_notes_folder_ask_before_spreading() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let ids: Vec<String> = (0..20)
        .map(|i| a.create("", &format!("# Note {i}\n\nbody\n")))
        .collect();
    converge(&[&a, &b]).await;
    // 15 note files disappear on the phone (another program, a sync tool, …).
    for i in 0..15 {
        std::fs::remove_file(b.dir.path().join(format!("notes/Note {i}.md"))).unwrap();
    }
    let q = b.sync().await.question.expect("asks");
    assert_eq!((q.count, q.from_here), (15, 15));
    assert!(q.devices.is_empty());
    a.sync().await;
    assert!(
        ids.iter().all(|id| a.meta(id).deleted.is_none()),
        "not spread"
    );

    // "Keep my notes" puts the files back.
    assert!(b.engine.answer_deletions(&q.token, false));
    let r = b.sync().await;
    assert!(r.question.is_none());
    assert_eq!(b.l().len(), 20);
    assert!(b.dir.path().join("notes/Note 3.md").is_file());
    assert_eq!(b.body(&ids[3]), "# Note 3\n\nbody\n");
    converge(&[&a, &b]).await;
    assert!(ids.iter().all(|id| a.meta(id).deleted.is_none()));
}

#[tokio::test]
async fn oversized_answers_from_the_storage_are_refused_cleanly() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev(&mem, "Laptop");
    let b = dev_with(custom(&ts, true), "Phone", None);
    let small = a.create("", "# Small\n");
    let other = a.create("", "# Other\n");
    let link = a.l().save_attachment(&small, b"IMG", "png").unwrap();
    a.edit(&small, &format!("# Small\n\n![x]({link})\n"));
    a.sync().await;

    // An attachment that says it's 300 MB is skipped; everything else arrives.
    *ts.claim_size.lock().unwrap() = Some((".png".into(), 300 * 1024 * 1024));
    b.sync().await;
    assert_eq!(b.l().len(), 2);
    assert!(b.l().list_attachments().unwrap().is_empty());

    // A note object bigger than any note is left alone; the others sync.
    a.edit(&small, "# Small\n\nchanged\n");
    a.edit(&other, "# Other\n\nchanged\n");
    a.sync().await;
    *ts.claim_size.lock().unwrap() = Some(("Small.md".into(), 11 * 1024 * 1024));
    let r = b.sync().await;
    assert!(r.skipped >= 1);
    assert_eq!(b.body(&other), "# Other\n\nchanged\n");
    assert_ne!(b.body(&small), "# Small\n\nchanged\n");

    // An index that says it's 100 MB stops the sync with a clear message...
    a.edit(&other, "# Other\n\nagain\n");
    a.sync().await;
    *ts.claim_size.lock().unwrap() = Some(("manifest.json".into(), 100 * 1024 * 1024));
    match b.engine.sync(&b.lib).await {
        Err(Error::Remote(m)) => assert!(m.contains("too big"), "{m}"),
        other => panic!("expected a clear error, got {other:?}"),
    }
    // ... and so does one that says it's tiny but sends more.
    *ts.claim_size.lock().unwrap() = Some(("manifest.json".into(), 10));
    match b.engine.sync(&b.lib).await {
        Err(Error::Remote(m)) => assert!(m.contains("too big"), "{m}"),
        other => panic!("expected a clear error, got {other:?}"),
    }
    assert_eq!(b.body(&other), "# Other\n\nchanged\n", "nothing changed");

    // Back to normal: everything arrives.
    *ts.claim_size.lock().unwrap() = None;
    converge(&[&a, &b]).await;
    assert_eq!(b.body(&small), "# Small\n\nchanged\n");
    assert_eq!(b.l().list_attachments().unwrap().len(), 1);
}

#[tokio::test]
async fn damaged_base_file_does_not_crash_sync() {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Laptop"), dev(&store, "Phone"));
    let id = a.create("", PLAN);
    converge(&[&a, &b]).await;
    let old = get_bytes(&store, ".notter/manifest.json").await;
    b.edit(&id, "# Plan\n\nline one (B)\n\nline two\n\nline three\n");
    b.sync().await;
    // The storage goes back to an older index (older than the phone's last
    // sync) and the phone's copy of the last synced text is damaged.
    put_bytes(&store, ".notter/manifest.json", old).await;
    for f in walk(&b.dir.path().join("state/base")) {
        std::fs::write(&f, "damaged").unwrap();
    }
    let r = b.engine.sync(&b.lib).await;
    assert!(r.is_ok(), "{r:?}");
    converge(&[&a, &b]).await;
    let all: String = a.texts().values().cloned().collect();
    assert!(all.contains("line one (B)"), "{all}");
}

#[tokio::test]
async fn first_encrypted_sync_to_a_busy_webdav_server_succeeds() {
    // rclone's WebDAV server answers the parallel folder creations of a first
    // sync with "423 Locked": the uploads try again and the sync succeeds.
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev_with(custom(&ts, false), "Phone", PASS);
    for i in 0..12 {
        a.create("", &format!("# Note {i}\n"));
    }
    ts.locked_puts.store(6, Ordering::SeqCst);
    let r = a.engine.sync(&a.lib).await;
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(ts.locked_puts.load(Ordering::SeqCst), 0);
    let b = dev_with(BackendConfig::Memory(mem.clone()), "Laptop", PASS);
    b.sync().await;
    assert_eq!(b.l().len(), 12);
}

#[tokio::test]
async fn a_crash_inside_sync_is_reported_as_an_error() {
    let mem = Arc::new(InMemory::new());
    let ts = TestStore::new(mem.clone());
    let a = dev_with(custom(&ts, true), "Laptop", None);
    a.create("", "# Hi\n");
    ts.panic_on_get.store(true, Ordering::SeqCst);
    match a.engine.sync(&a.lib).await {
        Err(Error::Other(m)) => assert!(m.contains("unexpected problem"), "{m}"),
        other => panic!("expected an error, got {other:?}"),
    }
    ts.panic_on_get.store(false, Ordering::SeqCst);
    // The next sync works as usual (plain storage stays readable by 0.5).
    a.sync().await;
    assert_eq!(manifest_json(&mem).await["version"], 1);
}

// ---------------------------------------------------------------------------
// The notes folder moves (Android: inside the app <-> a visible folder)
// ---------------------------------------------------------------------------

/// The phone's notes are copied to `Documents/Notter`, the old folder removed
/// and the library opened at the new one (`told`: the sync state was told
/// about the move), then a note is deleted there with a file manager.
async fn moved_phone(told: bool) -> (Dev, Dev, String) {
    let store = Arc::new(InMemory::new());
    let (a, b) = (dev(&store, "Phone"), dev(&store, "Laptop"));
    a.create("", "# Keep\n\nstays\n");
    let gone = a.create("", "# Gone\n\nremoved after the move\n");
    converge(&[&a, &b]).await;
    let old = a.dir.path().join("notes");
    let new = a.dir.path().join("Documents/Notter");
    copy_dir(&old, &new);
    let state = a.dir.path().join("state");
    if told {
        assert!(notter_core::sync::notes_folder_moved(&state, &old, &new).unwrap());
        // Only about the folder the state was made with.
        assert!(!notter_core::sync::notes_folder_moved(&state, &old, &new).unwrap());
    }
    std::fs::remove_dir_all(&old).unwrap();
    let mut lib = Library::open_in_memory(&new).unwrap();
    let snapshot = lib.stat_snapshot();
    lib.apply_scan(notter_core::library::scan(&new, &snapshot))
        .unwrap();
    let phone = Dev {
        dir: a.dir,
        lib: Mutex::new(lib),
        engine: a.engine,
    };
    std::fs::remove_file(new.join("Gone.md")).unwrap();
    (phone, b, gone)
}

#[tokio::test]
async fn a_moved_notes_folder_keeps_syncing_where_it_left_off() {
    let (phone, laptop, gone) = moved_phone(true).await;
    let r = phone.sync().await;
    assert!(r.conflicts.is_empty() && r.question.is_none(), "{r:?}");
    laptop.sync().await;
    // Sync still knew the note had been synced: the deletion reached the laptop.
    assert!(laptop.meta(&gone).deleted.is_some());
    assert_eq!(phone.titles(), ["Keep"]);
    assert_eq!(laptop.titles(), ["Gone", "Keep"]);
}

#[tokio::test]
async fn a_moved_folder_sync_wasnt_told_about_starts_over_safely() {
    // Taken as another folder of notes: nothing is taken as deleted.
    let (phone, laptop, gone) = moved_phone(false).await;
    phone.sync().await;
    laptop.sync().await;
    assert!(laptop.meta(&gone).deleted.is_none());
    assert!(phone.l().get(&gone).is_some(), "came back");
}
