//! Runs sync in the background: on launch, a few seconds after edits, every
//! 60 seconds, when the app goes to the background or closes, and on "Sync now".
//! Also refreshes the daily exchange rates for currency math.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use notter_core::sync::{BackendConfig, SyncConfig, SyncEngine, SyncReport};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::secrets::Secrets;
use crate::settings::{Settings, SyncSettings};
use crate::state::{AppState, LIBRARY_CHANGED};

pub const SECRET_KEY: &str = "sync-secret";
pub const PASSPHRASE_KEY: &str = "sync-passphrase";
const SYNC_STATUS: &str = "sync-status";
const EVERY: Duration = Duration::from_secs(60);
const AFTER_EDIT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// "off", "idle", "syncing", "offline" or "error".
    pub state: &'static str,
    pub message: Option<String>,
    pub last_sync: Option<i64>,
}

pub struct SyncManager {
    engine: Mutex<Option<Arc<SyncEngine>>>,
    status: Mutex<SyncStatus>,
    wake: Notify,
    edited: Notify,
    running: tokio::sync::Mutex<()>,
}

impl Default for SyncManager {
    fn default() -> Self {
        Self {
            engine: Mutex::new(None),
            status: Mutex::new(SyncStatus {
                state: "off",
                message: None,
                last_sync: None,
            }),
            wake: Notify::new(),
            edited: Notify::new(),
            running: tokio::sync::Mutex::new(()),
        }
    }
}

fn now_ms() -> i64 {
    notter_core::note::now_ms()
}

/// Builds the sync configuration from settings + stored secrets.
/// `Ok(None)` means sync is turned off.
pub fn build_config(
    s: &SyncSettings,
    device_name: &str,
    secret: Option<String>,
    passphrase: Option<String>,
) -> Result<Option<SyncConfig>, String> {
    let need = |v: &str, what: &str| -> Result<String, String> {
        let v = v.trim();
        if v.is_empty() {
            Err(format!("Please enter the {what}."))
        } else {
            Ok(v.to_string())
        }
    };
    let backend = match s.provider.as_str() {
        "s3" => BackendConfig::S3 {
            endpoint: need(&s.s3_endpoint, "endpoint")?,
            bucket: need(&s.s3_bucket, "bucket name")?,
            region: if s.s3_region.trim().is_empty() {
                "auto".into()
            } else {
                s.s3_region.trim().into()
            },
            access_key: need(&s.s3_access_key, "Access Key ID")?,
            secret_key: need(secret.as_deref().unwrap_or(""), "Secret Access Key")?,
            prefix: s.s3_prefix.trim().trim_matches('/').to_string(),
        },
        "webdav" => BackendConfig::WebDav {
            url: need(&s.webdav_url, "server URL")?,
            username: s.webdav_username.trim().to_string(),
            password: secret.unwrap_or_default(),
        },
        _ => return Ok(None),
    };
    let passphrase = if s.encryption {
        let p = passphrase.unwrap_or_default();
        if p.chars().count() < 8 {
            return Err("Please enter an encryption passphrase of at least 8 characters.".into());
        }
        Some(p)
    } else {
        None
    };
    let device_name = if device_name.trim().is_empty() {
        "Device".to_string()
    } else {
        device_name.trim().to_string()
    };
    Ok(Some(SyncConfig {
        backend,
        device_name,
        passphrase,
    }))
}

fn describe(e: &notter_core::Error) -> (&'static str, String) {
    match e {
        notter_core::Error::Offline(m) => (
            "offline",
            format!("Offline: changes will sync when you're back online. ({m})"),
        ),
        notter_core::Error::Auth(m) => ("error", format!("Sign-in failed: {m}")),
        other => ("error", other.to_string()),
    }
}

impl SyncManager {
    pub fn status(&self) -> SyncStatus {
        self.status.lock().expect("sync status").clone()
    }

    fn set_status(
        &self,
        app: &AppHandle,
        state: &'static str,
        message: Option<String>,
        synced_now: bool,
    ) {
        let status = {
            let mut s = self.status.lock().expect("sync status");
            s.state = state;
            s.message = message;
            if synced_now {
                s.last_sync = Some(now_ms());
            }
            s.clone()
        };
        let _ = app.emit(SYNC_STATUS, status);
    }

    /// (Re)creates the sync engine from the saved settings and secrets.
    pub fn configure(&self, app: &AppHandle) -> Result<bool, String> {
        let state = app.state::<AppState>();
        let settings = state.settings();
        let secrets = secrets_of(app);
        let config = build_config(
            &settings.sync,
            &settings.device_name,
            secrets.get(SECRET_KEY),
            secrets.get(PASSPHRASE_KEY),
        );
        let engine = match config {
            Ok(Some(cfg)) => Some(Arc::new(
                SyncEngine::new(cfg, state.data_dir.join("sync")).map_err(|e| e.to_string())?,
            )),
            Ok(None) => None,
            Err(e) => {
                *self.engine.lock().expect("engine") = None;
                self.set_status(app, "error", Some(e.clone()), false);
                return Err(e);
            }
        };
        let on = engine.is_some();
        *self.engine.lock().expect("engine") = engine;
        if on {
            self.set_status(app, "idle", None, false);
            self.wake.notify_one();
        } else {
            self.set_status(app, "off", None, false);
        }
        Ok(on)
    }

    /// Sync as soon as possible.
    pub fn kick(&self) {
        self.wake.notify_one();
    }

    /// Something changed locally: sync a few seconds after edits stop.
    pub fn edited(&self) {
        self.edited.notify_one();
    }

    /// Runs one sync now and waits for it.
    pub async fn run_once(&self, app: &AppHandle) -> Result<Option<SyncReport>, String> {
        let Some(engine) = self.engine.lock().expect("engine").clone() else {
            return Ok(None);
        };
        let Ok(lib) = app.state::<AppState>().library() else {
            return Ok(None);
        };
        let _one_at_a_time = self.running.lock().await;
        let last = self.status().last_sync;
        let _ = last;
        self.set_status(app, "syncing", None, false);
        match engine.sync(&lib).await {
            Ok(report) => {
                let message = if report.conflicts.is_empty() {
                    None
                } else {
                    Some(format!(
                        "Edited on two devices, both versions kept: {}",
                        report.conflicts.join(", ")
                    ))
                };
                self.set_status(app, "idle", message, true);
                if !report.changes.is_empty() {
                    let _ = app.emit(LIBRARY_CHANGED, report.changes.clone());
                }
                Ok(Some(report))
            }
            Err(e) => {
                let (state, message) = describe(&e);
                log::warn!("sync failed: {e}");
                self.set_status(app, state, Some(message.clone()), false);
                Err(message)
            }
        }
    }
}

pub fn secrets_of(app: &AppHandle) -> Secrets {
    let state = app.state::<AppState>();
    Secrets::new(&app.config().identifier, &state.data_dir)
}

/// Starts the background sync loop and the exchange-rate refresher.
pub fn start(app: AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let mgr = a.state::<AppState>().sync.clone();
        let _ = mgr.configure(&a);
        tokio::time::sleep(Duration::from_secs(2)).await;
        loop {
            let _ = mgr.run_once(&a).await;
            tokio::select! {
                _ = mgr.wake.notified() => {}
                _ = tokio::time::sleep(EVERY) => {}
                _ = mgr.edited.notified() => {
                    // Wait until edits pause for a few seconds.
                    loop {
                        tokio::select! {
                            _ = mgr.edited.notified() => continue,
                            _ = mgr.wake.notified() => break,
                            _ = tokio::time::sleep(AFTER_EDIT) => break,
                        }
                    }
                }
            }
        }
    });

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        loop {
            refresh_rates(&app).await;
            tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
        }
    });
}

/// Downloads today's exchange rates (if currency math is on and they're old).
async fn refresh_rates(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.settings().currency_enabled {
        return;
    }
    let path = crate::state::rates_path(&state.data_dir);
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(20 * 60 * 60));
    if fresh {
        return;
    }
    // https://api.frankfurter.dev/v1/latest (European Central Bank rates, free, no key)
    match notter_core::sync::http_get_text("https://api.frankfurter.dev/v1", "latest").await {
        Ok(json) => match notter_core::math::parse_frankfurter_json(&json) {
            Ok(rates) => {
                if let Ok(text) = serde_json::to_string(&rates) {
                    let _ = notter_core::library::atomic_write(&path, text.as_bytes());
                }
                if let Ok(mut m) = state.math.write() {
                    m.set_exchange_rates(Some(rates));
                }
            }
            Err(e) => log::warn!("couldn't read exchange rates: {e}"),
        },
        Err(e) => log::info!("exchange rates not updated (offline?): {e}"),
    }
}

/// Applies new sync settings from the Settings screen.
pub fn save_settings(
    app: &AppHandle,
    config: SyncSettings,
    secret: Option<String>,
    passphrase: Option<String>,
    device_name: Option<String>,
) -> Result<Settings, String> {
    let state = app.state::<AppState>();
    let secrets = secrets_of(app);
    if let Some(s) = secret.filter(|s| !s.is_empty()) {
        secrets.set(SECRET_KEY, &s)?;
    }
    if let Some(p) = passphrase.filter(|p| !p.is_empty()) {
        secrets.set(PASSPHRASE_KEY, &p)?;
    }
    if !config.encryption {
        secrets.delete(PASSPHRASE_KEY);
    }
    let mut settings = state.settings();
    settings.sync = config;
    if let Some(name) = device_name.filter(|n| !n.trim().is_empty()) {
        settings.device_name = name.trim().to_string();
    }
    // Validate before saving, so a typo doesn't silently turn sync off.
    build_config(
        &settings.sync,
        &settings.device_name,
        secrets.get(SECRET_KEY),
        secrets.get(PASSPHRASE_KEY),
    )?;
    state.set_settings(settings.clone())?;
    state.sync.configure(app)?;
    Ok(settings)
}
