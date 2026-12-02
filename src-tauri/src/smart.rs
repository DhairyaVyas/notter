//! Smart search add-on: finds notes by meaning, not just matching words.
//!
//! The language model (≈ 31 MB, MIT licence) is downloaded only when the user
//! turns this on, checked against pinned hashes, and kept in the app data
//! folder. Each notes folder gets its own small vector index, kept up to date
//! in the background after edits and scans.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use notter_core::NoteMeta;
use notter_core::semantic::{
    self, MIN_SCORE, MODEL_FILES, MODEL_ID, Model, SemanticHit, VectorIndex,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::state::AppState;

const STATUS_EVENT: &str = "smart-status";
const BATCH: usize = 200;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartStatus {
    /// The model files are downloaded.
    pub installed: bool,
    /// The model is loaded and searches work.
    pub ready: bool,
    /// "downloading", "indexing" or null.
    pub busy: Option<String>,
    /// Notes in the meaning index.
    pub indexed: usize,
    /// Progress of the current download or indexing run.
    pub done: u64,
    pub total: u64,
    /// Download size in bytes.
    pub download_size: u64,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct SmartSearch {
    model: RwLock<Option<Arc<Model>>>,
    /// The open vector index and the notes folder it belongs to.
    index: Mutex<Option<(PathBuf, VectorIndex)>>,
    status: Mutex<SmartStatus>,
    wake: Notify,
}

fn model_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("addons").join("smart-search")
}

fn index_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("smart-search")
}

fn index_path(data_dir: &Path, root: &Path) -> PathBuf {
    index_dir(data_dir).join(format!(
        "{}.db",
        notter_core::library::short_hash(&root.to_string_lossy())
    ))
}

fn installed(data_dir: &Path) -> bool {
    let dir = model_dir(data_dir);
    MODEL_FILES
        .iter()
        .all(|f| f.verify_file(&dir, false).is_ok())
}

impl SmartSearch {
    /// Something changed in the notes: update the meaning index soon.
    pub fn kick(&self) {
        if self.model.read().expect("model").is_some() {
            self.wake.notify_one();
        }
    }

    pub fn status(&self, data_dir: &Path) -> SmartStatus {
        let mut s = self.status.lock().expect("status").clone();
        s.installed = installed(data_dir);
        s.ready = self.model.read().expect("model").is_some();
        s.download_size = MODEL_FILES.iter().map(|f| f.size).sum();
        s.indexed = self
            .index
            .lock()
            .expect("index")
            .as_ref()
            .map_or(0, |(_, i)| i.len());
        s
    }

    fn set(&self, app: &AppHandle, f: impl FnOnce(&mut SmartStatus)) {
        f(&mut self.status.lock().expect("status"));
        let data_dir = app.state::<AppState>().data_dir.clone();
        let _ = app.emit(STATUS_EVENT, self.status(&data_dir));
    }

    /// Notes whose meaning matches the query, best first (only reasonably close ones).
    /// With `only`, just those notes are ranked (the open folder, tag or filter).
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        only: Option<&HashSet<String>>,
    ) -> Vec<SemanticHit> {
        let Some(model) = self.model.read().expect("model").clone() else {
            return Vec::new();
        };
        let q = model.embed(query);
        let guard = self.index.lock().expect("index");
        let Some((_, index)) = guard.as_ref() else {
            return Vec::new();
        };
        index
            .search_where(&q, limit, |id| only.is_none_or(|o| o.contains(id)))
            .into_iter()
            .filter(|h| h.score >= MIN_SCORE)
            .collect()
    }

    fn load_model(&self, data_dir: &Path) -> Result<(), String> {
        let model = Model::load(&model_dir(data_dir)).map_err(|e| e.to_string())?;
        *self.model.write().expect("model") = Some(Arc::new(model));
        Ok(())
    }

    /// Brings the meaning index in line with the notes (only changed notes are re-read).
    fn reconcile(&self, app: &AppHandle) -> Result<(), String> {
        let Some(model) = self.model.read().expect("model").clone() else {
            return Ok(());
        };
        let state = app.state::<AppState>();
        let Ok(lib) = state.library() else {
            return Ok(());
        };
        let (root, metas): (PathBuf, Vec<NoteMeta>) = {
            let l = lib.lock().map_err(|e| e.to_string())?;
            (l.root().to_path_buf(), l.list())
        };
        // Open (or switch to) this folder's index.
        {
            let mut guard = self.index.lock().expect("index");
            if guard.as_ref().is_none_or(|(r, _)| r != &root) {
                let path = index_path(&state.data_dir, &root);
                std::fs::create_dir_all(path.parent().expect("dir")).map_err(|e| e.to_string())?;
                let idx =
                    VectorIndex::open(&path, MODEL_ID, model.dim()).map_err(|e| e.to_string())?;
                *guard = Some((root.clone(), idx));
            }
        }
        let live: Vec<&NoteMeta> = metas
            .iter()
            .filter(|m| m.deleted.is_none() && !m.locked)
            .collect();
        let keep: HashSet<&str> = live.iter().map(|m| m.id.as_str()).collect();
        let todo: Vec<&NoteMeta> = {
            let guard = self.index.lock().expect("index");
            let (_, idx) = guard.as_ref().expect("index open");
            live.into_iter()
                .filter(|m| idx.needs_update(&m.id, &semantic::content_key(m)))
                .collect()
        };
        let total = todo.len() as u64;
        if total > 0 {
            self.set(app, |s| {
                s.busy = Some("indexing".into());
                s.done = 0;
                s.total = total;
            });
        }
        let mut done = 0u64;
        for chunk in todo.chunks(BATCH) {
            // Read the batch with the library locked, embed without it.
            let docs: Vec<(NoteMeta, String)> = {
                let l = lib.lock().map_err(|e| e.to_string())?;
                chunk
                    .iter()
                    .filter_map(|m| l.read(&m.id).ok().map(|d| ((*m).clone(), d.body)))
                    .collect()
            };
            let vectors: Vec<(String, String, Option<Vec<f32>>)> = docs
                .iter()
                .map(|(m, body)| {
                    let v = semantic::may_embed(m, body).then(|| {
                        model.embed_note(&m.title, &m.folder, &notter_core::note::plain_text(body))
                    });
                    (m.id.clone(), semantic::content_key(m), v)
                })
                .collect();
            let mut guard = self.index.lock().expect("index");
            let Some((r, idx)) = guard.as_mut() else {
                break;
            };
            if r != &root {
                break; // the notes folder changed meanwhile
            }
            idx.begin().map_err(|e| e.to_string())?;
            for (id, key, v) in vectors {
                match v {
                    Some(v) => idx.upsert(&id, &key, &v).map_err(|e| e.to_string())?,
                    None => idx.remove(&id).map_err(|e| e.to_string())?,
                }
            }
            idx.commit().map_err(|e| e.to_string())?;
            drop(guard);
            done += chunk.len() as u64;
            if total > BATCH as u64 {
                self.set(app, |s| s.done = done);
            }
        }
        {
            let mut guard = self.index.lock().expect("index");
            if let Some((r, idx)) = guard.as_mut()
                && r == &root
            {
                idx.retain(|id| keep.contains(id))
                    .map_err(|e| e.to_string())?;
            }
        }
        if total > 0 {
            self.set(app, |s| {
                s.busy = None;
                s.done = total;
            });
        }
        Ok(())
    }
}

/// Loads the model (if downloaded) and keeps the index up to date in the background.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let smart = app.state::<AppState>().smart.clone();
        let data_dir = app.state::<AppState>().data_dir.clone();
        if installed(&data_dir) {
            let (s, d) = (smart.clone(), data_dir.clone());
            let loaded = tauri::async_runtime::spawn_blocking(move || s.load_model(&d)).await;
            if let Ok(Err(e)) = loaded {
                log::warn!("smart search model didn't load: {e}");
                smart.set(&app, |s| s.error = Some(e));
            }
        }
        // Let the app finish starting up first.
        tokio::time::sleep(Duration::from_secs(3)).await;
        loop {
            let (s, a) = (smart.clone(), app.clone());
            match tauri::async_runtime::spawn_blocking(move || s.reconcile(&a)).await {
                Ok(Err(e)) => log::warn!("smart search indexing failed: {e}"),
                Err(e) => log::warn!("smart search indexing stopped: {e}"),
                Ok(Ok(())) => {}
            }
            tokio::select! {
                _ = smart.wake.notified() => {
                    // Wait for edits to pause.
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                _ = tokio::time::sleep(Duration::from_secs(120)) => {}
            }
        }
    });
}

/// Downloads the model, checks it, and starts indexing.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    let smart = app.state::<AppState>().smart.clone();
    let data_dir = app.state::<AppState>().data_dir.clone();
    let dir = model_dir(&data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let total: u64 = MODEL_FILES.iter().map(|f| f.size).sum();
    smart.set(app, |s| {
        s.busy = Some("downloading".into());
        s.done = 0;
        s.total = total;
        s.error = None;
    });
    let result = async {
        let mut done = 0u64;
        for f in MODEL_FILES.iter() {
            if f.verify_file(&dir, true).is_ok() {
                done += f.size;
                continue;
            }
            let (base, name) = f.url.rsplit_once('/').ok_or("bad model URL")?;
            let bytes = notter_core::sync::http_get_bytes(base, name, f.size)
                .await
                .map_err(|e| format!("Couldn't download the smart search model: {e}"))?;
            f.verify(&bytes).map_err(|e| e.to_string())?;
            notter_core::library::atomic_write(&dir.join(f.name), &bytes)
                .map_err(|e| e.to_string())?;
            done += f.size;
            smart.set(app, |s| s.done = done);
        }
        let (s, d) = (smart.clone(), data_dir.clone());
        tauri::async_runtime::spawn_blocking(move || s.load_model(&d))
            .await
            .map_err(|e| e.to_string())??;
        Ok::<(), String>(())
    }
    .await;
    smart.set(app, |s| {
        s.busy = None;
        s.error = result.as_ref().err().cloned();
    });
    if result.is_ok() {
        smart.wake.notify_one();
    }
    result
}

/// Unloads the model and deletes it and the meaning indexes.
pub fn remove(app: &AppHandle) -> Result<(), String> {
    let smart = app.state::<AppState>().smart.clone();
    let data_dir = app.state::<AppState>().data_dir.clone();
    *smart.model.write().expect("model") = None;
    *smart.index.lock().expect("index") = None;
    for dir in [model_dir(&data_dir), index_dir(&data_dir)] {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    smart.set(app, |s| *s = SmartStatus::default());
    Ok(())
}

// ---- commands ------------------------------------------------------------------

#[tauri::command]
pub async fn smart_status(app: AppHandle) -> Result<SmartStatus, String> {
    let state = app.state::<AppState>();
    Ok(state.smart.status(&state.data_dir))
}

#[tauri::command]
pub async fn smart_install(app: AppHandle) -> Result<SmartStatus, String> {
    install(&app).await?;
    let state = app.state::<AppState>();
    Ok(state.smart.status(&state.data_dir))
}

#[tauri::command]
pub async fn smart_remove(app: AppHandle) -> Result<SmartStatus, String> {
    remove(&app)?;
    let state = app.state::<AppState>();
    Ok(state.smart.status(&state.data_dir))
}

#[tauri::command]
pub async fn smart_search(
    app: AppHandle,
    query: String,
    limit: Option<usize>,
    only: Option<Vec<String>>,
) -> Result<Vec<SemanticHit>, String> {
    let smart = app.state::<AppState>().smart.clone();
    let limit = limit.unwrap_or(30).min(200);
    let only: Option<HashSet<String>> = only.map(|ids| ids.into_iter().collect());
    tauri::async_runtime::spawn_blocking(move || smart.search(&query, limit, only.as_ref()))
        .await
        .map_err(|e| e.to_string())
}
