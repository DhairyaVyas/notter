//! Shared app state: settings, the open notes library, and the file watcher.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use notter_core::Library;
use notter_core::library::{scan, scan_paths};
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
    /// Locked notes: the in-memory key session.
    pub lock: crate::lock::LockState,
    library: RwLock<Option<SharedLibrary>>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

/// Event sent to the UI when notes changed outside the UI's own actions
/// (another program, sync, the initial scan).
pub const LIBRARY_CHANGED: &str = "library-changed";

impl AppState {
    pub fn new(data_dir: PathBuf) -> Self {
        let settings = Settings::load(&data_dir);
        let mut math = notter_core::math::MathEngine::new();
        math.set_exchange_rates(load_cached_rates(&data_dir));
        Self {
            lock: crate::lock::LockState::new(&data_dir),
            data_dir,
            settings: Mutex::new(settings),
            math: RwLock::new(math),
            sync: Arc::new(crate::sync::SyncManager::default()),
            library: RwLock::new(None),
            watcher: Mutex::new(None),
        }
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

    pub fn has_library(&self) -> bool {
        self.library.read().expect("library lock").is_some()
    }

    /// Opens the notes folder: loads the cached index immediately (fast start),
    /// then rescans the folder and starts watching it in the background.
    pub fn open_library(&self, app: &AppHandle, folder: &Path) -> Result<(), String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("Can't create the notes folder: {e}"))?;
        let index_path = self.data_dir.join("index.sqlite");
        let lib = Library::open(folder, &index_path).map_err(|e| e.to_string())?;
        let shared: SharedLibrary = Arc::new(Mutex::new(lib));

        // Images in notes are shown through the asset protocol; allow this folder only.
        let _ = app.asset_protocol_scope().allow_directory(folder, true);

        *self.watcher.lock().expect("watcher lock") = None; // stop watching the old folder
        *self.library.write().expect("library lock") = Some(shared.clone());

        let app = app.clone();
        let root = folder.to_path_buf();
        std::thread::Builder::new()
            .name("notes-initial-scan".into())
            .spawn(move || {
                full_rescan(&app, &shared, &root);
                if let Ok(purged) = shared.lock().expect("library").purge_expired(30) {
                    if !purged.is_empty() {
                        emit_changes(&app, notter_core::Changes { removed: purged, ..Default::default() });
                    }
                }
                start_watcher(&app, shared, root);
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn emit_changes(app: &AppHandle, changes: notter_core::Changes) {
    if !changes.is_empty() {
        let _ = app.emit(LIBRARY_CHANGED, changes);
        // Changed by another program: sync it too.
        app.state::<AppState>().sync.edited();
    }
}

/// Walks the whole folder without holding the lock, then applies the result.
pub fn full_rescan(app: &AppHandle, lib: &SharedLibrary, root: &Path) {
    let snapshot = lib.lock().expect("library").stat_snapshot();
    let result = scan(root, &snapshot);
    let applied = lib.lock().expect("library").apply_scan(result);
    match applied {
        Ok(changes) => emit_changes(app, changes),
        Err(e) => log::warn!("scan failed: {e}"),
    }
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
            while let Ok(first) = rx.recv() {
                let mut paths = Vec::new();
                let mut need_full = false;
                let mut collect = |ev: notify::Result<notify::Event>| match ev {
                    Ok(ev) => {
                        if ev.need_rescan() {
                            need_full = true;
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

// ---- exchange rates for currency math --------------------------------------

pub fn rates_path(data_dir: &Path) -> PathBuf {
    data_dir.join("exchange-rates.json")
}

fn load_cached_rates(data_dir: &Path) -> Option<notter_core::math::ExchangeRates> {
    let text = std::fs::read_to_string(rates_path(data_dir)).ok()?;
    serde_json::from_str(&text).ok()
}
