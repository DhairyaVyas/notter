//! Automatic daily backups (Settings → Backup): once a day a zip of every
//! note ("Notter daily backup 2026-12-09.zip", notter_core::archive::daily_backup)
//! in a folder the user picked, the newest 10 kept.
//!
//! * Desktop: while Notter runs (also in the tray), looked at every 30
//!   minutes. The folder is picked in the system's own dialog and kept in
//!   `<app data>/backup.json`, not in the settings, so the page can't name a
//!   place to write to.
//! * Android: when Notter is opened (at most once a day). The folder is picked
//!   with Android's folder picker and kept by NotterPlugin (AutoBackup.kt);
//!   the zip is made in the app's cache and copied there.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;

const STATUS_FILE: &str = "backup.json";
/// Look this often whether today's backup is still to make (desktop).
#[cfg_attr(mobile, allow(dead_code))]
const EVERY: Duration = Duration::from_secs(30 * 60);
/// The UI is told when a backup ran (Settings → Backup shows it).
const STATUS_EVENT: &str = "backup-status";

/// What this device remembers about its automatic backups.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    /// Desktop: the folder (picked in the system's dialog).
    folder: Option<PathBuf>,
    /// Android: the folder's name, as the picker gave it.
    folder_name: Option<String>,
    /// The day of the last backup that worked ("2026-12-09").
    last_day: Option<String>,
    /// When it was made (ms since 1970).
    last: i64,
    /// Its file name.
    file: String,
    /// What went wrong the last time, if it did.
    error: Option<String>,
}

/// Settings → Backup.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    /// Automatic backups work on this device.
    pub supported: bool,
    pub enabled: bool,
    /// Where they go ("" not chosen yet).
    pub folder: String,
    /// The last one that worked: when (ms since 1970, 0 none) and its file name.
    pub last: i64,
    pub file: String,
    pub error: Option<String>,
}

fn load(data_dir: &Path) -> Saved {
    std::fs::read_to_string(data_dir.join(STATUS_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(data_dir: &Path, saved: &Saved) {
    let json = serde_json::to_string_pretty(saved).unwrap_or_default();
    if let Err(e) = notter_core::library::atomic_write(&data_dir.join(STATUS_FILE), json.as_bytes())
    {
        log::warn!("couldn't save the backup status: {e}");
    }
}

fn status_of(state: &AppState) -> BackupStatus {
    let saved = load(&state.data_dir);
    let folder = saved
        .folder
        .as_ref()
        .map(|p| p.display().to_string())
        .or(saved.folder_name)
        .unwrap_or_default();
    BackupStatus {
        supported: cfg!(any(desktop, target_os = "android")),
        enabled: state.settings().auto_backup,
        folder,
        last: saved.last,
        file: saved.file,
        error: saved.error,
    }
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

/// Makes today's backup if it's due (or `now`). Returns whether one ran.
async fn run(app: &AppHandle, now: bool) -> Result<bool, String> {
    // One at a time (Back Up Now while the daily one runs).
    static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = RUNNING.lock().await;
    let state = app.state::<AppState>();
    if !now && !state.settings().auto_backup {
        return Ok(false);
    }
    let saved = load(&state.data_dir);
    let day = today();
    if !now && saved.last_day.as_deref() == Some(&day.format("%Y-%m-%d").to_string()) {
        return Ok(false);
    }
    let root = state
        .library()?
        .lock()
        .map_err(|e| e.to_string())?
        .root()
        .to_path_buf();
    let made = make(app, &state, &saved, &root, day).await;
    let mut next = load(&state.data_dir);
    match &made {
        Ok(file) => {
            next.last_day = Some(day.format("%Y-%m-%d").to_string());
            next.last = Local::now().timestamp_millis();
            next.file = file.clone();
            next.error = None;
        }
        Err(e) => {
            log::warn!("automatic backup failed: {e}");
            next.error = Some(e.clone());
        }
    }
    save(&state.data_dir, &next);
    let _ = app.emit(STATUS_EVENT, status_of(&state));
    made.map(|_| true)
}

/// Writes the zip; returns its file name.
#[cfg(desktop)]
async fn make(
    _app: &AppHandle,
    _state: &AppState,
    saved: &Saved,
    root: &Path,
    day: NaiveDate,
) -> Result<String, String> {
    let Some(dir) = saved.folder.clone() else {
        return Err("Choose a folder for the backups first.".into());
    };
    let root = root.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        notter_core::archive::daily_backup(&root, &dir, day)
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|(path, _)| {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
    .map_err(|e| e.to_string())
}

/// Android: the zip is made in the cache, then copied to the folder picked
/// (AutoBackup.kt, which also deletes the oldest beyond 10).
#[cfg(target_os = "android")]
async fn make(
    app: &AppHandle,
    state: &AppState,
    saved: &Saved,
    root: &Path,
    day: NaiveDate,
) -> Result<String, String> {
    if saved.folder_name.is_none() {
        return Err("Choose a folder for the backups first.".into());
    }
    let tmp = state.data_dir.join("backup-tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let root = root.to_path_buf();
    let dir = tmp.clone();
    let made = tauri::async_runtime::spawn_blocking(move || {
        notter_core::archive::daily_backup(&root, &dir, day)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string());
    let result = match made {
        Ok((path, _)) => {
            let name = notter_core::archive::backup_file_name(day);
            let args = serde_json::json!({ "path": path.to_string_lossy(), "name": name, "keep": notter_core::archive::KEEP_BACKUPS });
            phone(app)
                .run_mobile_plugin_async::<serde_json::Value>("saveBackup", args)
                .await
                .map(|_| name)
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

#[cfg(target_os = "ios")]
async fn make(
    _app: &AppHandle,
    _state: &AppState,
    _saved: &Saved,
    _root: &Path,
    _day: NaiveDate,
) -> Result<String, String> {
    Err("Automatic backups aren't available here.".into())
}

#[cfg(target_os = "android")]
fn phone(app: &AppHandle) -> tauri::plugin::PluginHandle<tauri::Wry> {
    app.state::<crate::mobile::NotterMobile<tauri::Wry>>()
        .0
        .clone()
}

/// Starts the daily backups (after the notes folder was read once).
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Let the first scan and sync go first.
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let _ = run(&app, false).await;
            #[cfg(mobile)]
            break;
            #[cfg(desktop)]
            tokio::time::sleep(EVERY).await;
        }
    });
}

#[tauri::command]
pub async fn backup_status(state: tauri::State<'_, AppState>) -> Result<BackupStatus, String> {
    Ok(status_of(&state))
}

/// "Choose Folder…": the system's folder picker (Android's on a phone).
/// The status afterwards (the folder unchanged if cancelled).
#[tauri::command]
pub async fn backup_choose_folder(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<BackupStatus, String> {
    #[cfg(desktop)]
    {
        let _ = &app;
        let mut saved = load(&state.data_dir);
        if let Some(dir) =
            crate::commands::ask_folder(&window, "Folder for Daily Backups", saved.folder.clone())
                .await?
        {
            let root = state
                .library()?
                .lock()
                .map_err(|e| e.to_string())?
                .root()
                .to_path_buf();
            if dir.starts_with(&root) {
                return Err("Choose a folder outside the notes folder for the backups.".into());
            }
            saved.folder = Some(dir);
            saved.error = None;
            save(&state.data_dir, &saved);
        }
    }
    #[cfg(target_os = "android")]
    {
        let _ = &window;
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Picked {
            name: Option<String>,
        }
        // Never inside the notes folder (each day's zip would hold the ones before).
        let notes = state
            .library()?
            .lock()
            .map_err(|e| e.to_string())?
            .root()
            .to_string_lossy()
            .into_owned();
        let picked: Picked = phone(&app)
            .run_mobile_plugin_async("chooseBackupFolder", serde_json::json!({ "notes": notes }))
            .await
            .map_err(|e| e.to_string())?;
        if let Some(name) = picked.name {
            let mut saved = load(&state.data_dir);
            saved.folder_name = Some(name);
            saved.error = None;
            save(&state.data_dir, &saved);
        }
    }
    #[cfg(target_os = "ios")]
    let _ = (&app, &window);
    Ok(status_of(&state))
}

/// "Back Up Now".
#[tauri::command]
pub async fn backup_now(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<BackupStatus, String> {
    run(&app, true).await?;
    Ok(status_of(&state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips() {
        let dir = std::env::temp_dir().join(format!("notter-backup-status-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).last_day.is_none());
        let saved = Saved {
            folder: Some(PathBuf::from("/backups")),
            last_day: Some("2026-12-09".into()),
            last: 5,
            file: "Notter daily backup 2026-12-09.zip".into(),
            ..Default::default()
        };
        save(&dir, &saved);
        let back = load(&dir);
        assert_eq!(back.folder, saved.folder);
        assert_eq!(back.last_day.as_deref(), Some("2026-12-09"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
