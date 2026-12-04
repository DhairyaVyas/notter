//! Shared app state: settings, the open notes library, and the file watcher.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use notter_core::Library;
use notter_core::library::{plan_scan, scan_paths};
use tauri::{AppHandle, Emitter, Manager};

use crate::settings::Settings;

pub type SharedLibrary = Arc<Mutex<Library>>;

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    /// Math engine (with the last known exchange rates).
    pub math: RwLock<notter_core::math::MathEngine>,
    /// Background sync.
    pub sync: Arc<crate::sync::SyncManager>,
    /// Smart (meaning) search add-on.
    pub smart: Arc<crate::smart::SmartSearch>,
    /// Locked notes: the in-memory key session.
    pub lock: crate::lock::LockState,
    /// Reminder notifications.
    pub reminders: Arc<crate::reminders::Reminders>,
    library: RwLock<Option<SharedLibrary>>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    progress: Mutex<ScanProgress>,
    /// The notes folder the user just chose in the folder picker (desktop),
    /// for `set_notes_folder`: the page never sends a path itself.
    pub picked_folder: Mutex<Option<PathBuf>>,
    /// Folders pictures were shown from this session (see `allow_pictures`).
    asset_dirs: Mutex<AssetDirs>,
}

#[derive(Default)]
struct AssetDirs {
    allowed: Vec<PathBuf>,
    forbidden: Vec<PathBuf>,
}

/// Event sent to the UI when notes changed outside the UI's own actions
/// (another program, sync, the initial scan).
pub const LIBRARY_CHANGED: &str = "library-changed";

impl AppState {
    pub fn new(data_dir: PathBuf) -> Self {
        // Settings, the sync password file (without a keychain), indexes and
        // history: only for this user (Linux, macOS).
        crate::secrets::make_private_dir(&data_dir);
        let settings = Settings::load(&data_dir);
        let mut math = notter_core::math::MathEngine::new();
        math.set_exchange_rates(load_cached_rates(&data_dir));
        Self {
            lock: crate::lock::LockState::new(&data_dir),
            data_dir,
            settings: Mutex::new(settings),
            math: RwLock::new(math),
            sync: Arc::new(crate::sync::SyncManager::default()),
            smart: Arc::new(crate::smart::SmartSearch::default()),
            reminders: Arc::new(crate::reminders::Reminders::default()),
            library: RwLock::new(None),
            watcher: Mutex::new(None),
            progress: Mutex::new(ScanProgress {
                finished: true,
                ..Default::default()
            }),
            picked_folder: Mutex::new(None),
            asset_dirs: Mutex::new(AssetDirs::default()),
        }
    }

    /// Pictures in notes are shown through Tauri's asset protocol: lets it
    /// read `folder` (the notes folder being opened) and no longer the notes
    /// folders opened before in this session. Tauri can't take a folder off
    /// its list again, so those are forbidden instead, unless one holds the
    /// other. Returns false when part of `folder` was forbidden that way
    /// earlier (the user went back to a folder): its pictures show again
    /// after Notter restarts.
    fn allow_pictures(&self, app: &AppHandle, folder: &Path) -> bool {
        let folder = folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf());
        let scope = app.asset_protocol_scope();
        let mut dirs = self.asset_dirs.lock().expect("asset dirs lock");
        let (keep, drop): (Vec<PathBuf>, Vec<PathBuf>) = std::mem::take(&mut dirs.allowed)
            .into_iter()
            .partition(|old| folder.starts_with(old) || old.starts_with(&folder));
        for old in drop {
            let _ = scope.forbid_directory(&old, true);
            dirs.forbidden.push(old);
        }
        dirs.allowed = keep;
        if !dirs.allowed.contains(&folder) {
            let _ = scope.allow_directory(&folder, true);
            dirs.allowed.push(folder.clone());
        }
        !dirs
            .forbidden
            .iter()
            .any(|f| folder.starts_with(f) || f.starts_with(&folder))
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().expect("settings lock").clone()
    }

    pub fn set_settings(&self, s: Settings) -> Result<(), String> {
        s.save(&self.data_dir).map_err(|e| e.to_string())?;
        *self.settings.lock().expect("settings lock") = s;
        Ok(())
    }

    /// The open library, or an error if no notes folder is set yet.
    pub fn library(&self) -> Result<SharedLibrary, String> {
        self.library
            .read()
            .expect("library lock")
            .clone()
            .ok_or_else(|| "No notes folder is open yet.".to_string())
    }

    /// Progress of the current (or last) big scan.
    pub fn progress(&self) -> ScanProgress {
        *self.progress.lock().expect("progress lock")
    }

    fn set_progress(&self, app: &AppHandle, p: ScanProgress) {
        *self.progress.lock().expect("progress lock") = p;
        let _ = app.emit(SCAN_PROGRESS, p);
    }

    /// Folder colours were a setting of each device before 0.6.1; now they're
    /// kept with the notes (and synced). Moves them over once.
    fn move_folder_colors_to(&self, lib: &mut Library) {
        let mut settings = self.settings();
        if settings.folder_colors.is_empty() {
            return;
        }
        match lib.adopt_folder_colors(&settings.folder_colors) {
            Ok(_) => {
                settings.folder_colors.clear();
                if let Err(e) = self.set_settings(settings) {
                    log::warn!("couldn't save settings after moving folder colours: {e}");
                }
            }
            Err(e) => log::warn!("couldn't move folder colours to the notes folder: {e}"),
        }
    }

    pub fn has_library(&self) -> bool {
        self.library.read().expect("library lock").is_some()
    }

    /// Opens the notes folder: loads the cached index immediately (fast start),
    /// then rescans the folder and starts watching it in the background.
    /// Returns false if its pictures show only after a restart (see `allow_pictures`).
    pub fn open_library(&self, app: &AppHandle, folder: &Path) -> Result<bool, String> {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("Can't create the notes folder: {e}"))?;
        let index_path = index_path_for(&self.data_dir, folder);
        let mut lib = Library::open(folder, &index_path).map_err(|e| e.to_string())?;
        prune_indexes(&self.data_dir, &index_path);
        self.move_folder_colors_to(&mut lib);
        // Version history lives in <app data>/history (never in the notes folder).
        match notter_core::HistoryStore::open_for_folder(&self.data_dir.join("history"), folder) {
            Ok(h) => lib.set_history(Some(h)),
            Err(e) => log::warn!("version history unavailable: {e}"),
        }
        // Edits, scans and sync that change reminders re-plan the notifications.
        let reminders = self.reminders.clone();
        lib.set_reminders_hook(Some(Arc::new(move || reminders.kick())));
        let shared: SharedLibrary = Arc::new(Mutex::new(lib));

        // Images in notes are shown through the asset protocol; this folder only.
        let pictures = self.allow_pictures(app, folder);

        *self.watcher.lock().expect("watcher lock") = None; // stop watching the old folder
        *self.library.write().expect("library lock") = Some(shared.clone());

        let app = app.clone();
        let root = folder.to_path_buf();
        std::thread::Builder::new()
            .name("notes-initial-scan".into())
            .spawn(move || {
                full_rescan(&app, &shared, &root);
                app.state::<AppState>().reminders.scanned();
                if let Ok(purged) = shared.lock().expect("library").purge_expired(30) {
                    if !purged.is_empty() {
                        emit_changes(
                            &app,
                            notter_core::Changes {
                                removed: purged,
                                ..Default::default()
                            },
                        );
                    }
                }
                if let Err(e) = shared.lock().expect("library").prune_history() {
                    log::warn!("couldn't tidy the version history: {e}");
                }
                start_watcher(&app, shared, root);
            })
            .map_err(|e| e.to_string())?;
        Ok(pictures)
    }
}

fn emit_changes(app: &AppHandle, changes: notter_core::Changes) {
    if !changes.is_empty() {
        let _ = app.emit(LIBRARY_CHANGED, changes);
        // Changed by another program: sync it too, and refresh smart search.
        let state = app.state::<AppState>();
        state.sync.edited();
        state.smart.kick();
    }
}

/// Event with the progress of a big scan (first time a folder is opened).
pub const SCAN_PROGRESS: &str = "scan-progress";
/// Scans with at least this many files to read show progress and fill the list in batches.
const BATCH: usize = 400;

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub done: usize,
    pub total: usize,
    pub finished: bool,
}

/// Walks the whole folder, then reads and indexes new/changed files. The lock
/// is only held while applying each batch, so the app stays usable, and big
/// scans (a newly opened folder) fill the note list as they go.
pub fn full_rescan(app: &AppHandle, lib: &SharedLibrary, root: &Path) {
    let started = std::time::Instant::now();
    let snapshot = lib.lock().expect("library").stat_snapshot();
    let mut plan = plan_scan(root, &snapshot);
    let total = plan.total();
    let state = app.state::<AppState>();
    if total >= BATCH {
        state.set_progress(
            app,
            ScanProgress {
                done: 0,
                total,
                finished: false,
            },
        );
        let mut done = 0;
        while let Some(batch) = plan.next_batch(BATCH) {
            done += batch.file_count();
            let applied = lib.lock().expect("library").apply_scan(batch);
            match applied {
                Ok(changes) => emit_changes(app, changes),
                Err(e) => log::warn!("scan failed: {e}"),
            }
            state.set_progress(
                app,
                ScanProgress {
                    done,
                    total,
                    finished: false,
                },
            );
        }
    }
    let applied = lib.lock().expect("library").apply_scan(plan.finish());
    match applied {
        Ok(changes) => emit_changes(app, changes),
        Err(e) => log::warn!("scan failed: {e}"),
    }
    if total >= BATCH {
        state.set_progress(
            app,
            ScanProgress {
                done: total,
                total,
                finished: true,
            },
        );
        log::info!(
            "indexed {total} notes in {} ms",
            started.elapsed().as_millis()
        );
    }
}

/// Each notes folder gets its own index, so switching back and forth is instant.
pub fn index_path_for(data_dir: &Path, folder: &Path) -> PathBuf {
    let key = folder.to_string_lossy();
    let hash = notter_core::library::short_hash(&key);
    data_dir.join("indexes").join(format!("{hash}.sqlite"))
}

/// Builds the index of a notes folder before it's opened (Android: the notes
/// were just moved there), so the note list is complete the moment it opens.
/// Best effort: a full scan when it opens does the same, only later.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn prepare_index(data_dir: &Path, folder: &Path) {
    let scanned = Library::open(folder, &index_path_for(data_dir, folder)).and_then(|mut lib| {
        let snapshot = lib.stat_snapshot();
        lib.apply_scan(notter_core::library::scan(folder, &snapshot))
    });
    if let Err(e) = scanned {
        log::warn!("couldn't index {} ahead: {e}", folder.display());
    }
}

/// Keeps the indexes of the three most recently used folders (and removes the
/// single index file older versions used).
fn prune_indexes(data_dir: &Path, current: &Path) {
    for old in ["index.sqlite", "index.sqlite-wal", "index.sqlite-shm"] {
        let _ = std::fs::remove_file(data_dir.join(old));
    }
    let _ = filetime_touch(current);
    let Ok(entries) = std::fs::read_dir(data_dir.join("indexes")) else {
        return;
    };
    let mut dbs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sqlite") && p != current)
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    dbs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in dbs.into_iter().skip(2) {
        for suffix in ["", "-wal", "-shm"] {
            let mut name = p.clone().into_os_string();
            name.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(name));
        }
    }
}

/// Marks an index as recently used.
fn filetime_touch(path: &Path) -> std::io::Result<()> {
    let f = std::fs::OpenOptions::new().append(true).open(path)?;
    f.set_modified(std::time::SystemTime::now())
}

fn start_watcher(app: &AppHandle, lib: SharedLibrary, root: PathBuf) {
    let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = match notify::recommended_watcher(tx) {
        Ok(w) => w,
        Err(e) => {
            log::warn!("file watching unavailable: {e}");
            return;
        }
    };
    if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
        log::warn!("can't watch {}: {e}", root.display());
        return;
    }
    let state = app.state::<AppState>();
    // Only keep this watcher if the library is still the current one.
    let still_current = state
        .library
        .read()
        .expect("library lock")
        .as_ref()
        .is_some_and(|l| Arc::ptr_eq(l, &lib));
    if !still_current {
        return;
    }
    *state.watcher.lock().expect("watcher lock") = Some(watcher);

    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("notes-watcher".into())
        .spawn(move || {
            // Collect events, then act once things are quiet for a moment
            // (so a program saving a file in several steps causes one update).
            let colors_file = notter_core::folder_colors::file_path(&root);
            let hidden_file = notter_core::hidden_folders::file_path(&root);
            let folder_prefs = || {
                (
                    notter_core::folder_colors::load(&root),
                    notter_core::hidden_folders::load(&root),
                )
            };
            let mut last_prefs = folder_prefs();
            while let Ok(first) = rx.recv() {
                let mut paths = Vec::new();
                let mut need_full = false;
                let mut colors_touched = false;
                let mut collect = |ev: notify::Result<notify::Event>| match ev {
                    Ok(ev) => {
                        if ev.need_rescan() {
                            need_full = true;
                        }
                        // Reading a file is reported too (Linux, Android): only a
                        // change counts, or every read of the colours would
                        // refresh the app, which reads them again.
                        if !is_read(&ev.kind)
                            && (ev.paths.contains(&colors_file) || ev.paths.contains(&hidden_file))
                        {
                            colors_touched = true;
                        }
                        paths.extend(ev.paths);
                    }
                    Err(_) => need_full = true,
                };
                collect(first);
                while let Ok(ev) = rx.recv_timeout(Duration::from_millis(200)) {
                    collect(ev);
                }
                // The watcher is dropped when another folder is opened.
                let current = app
                    .state::<AppState>()
                    .library
                    .read()
                    .expect("library lock")
                    .as_ref()
                    .is_some_and(|l| Arc::ptr_eq(l, &lib));
                if !current {
                    break;
                }
                paths.sort();
                paths.dedup();
                // Folder colours or hidden folders changed by another program
                // (Dropbox, OneDrive, …).
                if colors_touched {
                    let now = folder_prefs();
                    if now != last_prefs {
                        last_prefs = now;
                        emit_changes(
                            &app,
                            notter_core::Changes {
                                folders_changed: true,
                                ..Default::default()
                            },
                        );
                    }
                }
                let partial = if need_full {
                    None
                } else {
                    let snapshot = lib.lock().expect("library").stat_snapshot();
                    scan_paths(&root, &paths, &snapshot)
                };
                match partial {
                    Some(result) => {
                        let applied = lib.lock().expect("library").apply_scan(result);
                        match applied {
                            Ok(changes) => emit_changes(&app, changes),
                            Err(e) => log::warn!("partial scan failed: {e}"),
                        }
                    }
                    None => full_rescan(&app, &lib, &root),
                }
            }
        });
}

/// A file was only opened or read (not changed).
fn is_read(kind: &notify::EventKind) -> bool {
    use notify::event::{AccessKind, AccessMode, EventKind};
    matches!(
        kind,
        EventKind::Access(
            AccessKind::Open(_) | AccessKind::Read | AccessKind::Close(AccessMode::Read)
        )
    )
}

// ---- exchange rates for currency math --------------------------------------

pub fn rates_path(data_dir: &Path) -> PathBuf {
    data_dir.join("exchange-rates.json")
}

fn load_cached_rates(data_dir: &Path) -> Option<notter_core::math::ExchangeRates> {
    let text = std::fs::read_to_string(rates_path(data_dir)).ok()?;
    serde_json::from_str(&text).ok()
}
