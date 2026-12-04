//! Runs sync in the background: on launch, a few seconds after edits, every
//! 60 seconds, when the app goes to the background or closes, and on "Sync now".
//! Also refreshes the daily exchange rates for currency math.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use notter_core::sync::{BackendConfig, DeleteQuestion, SyncConfig, SyncEngine, SyncReport};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

use crate::secrets::Secrets;
use crate::settings::{Settings, SyncSettings};
use crate::state::{AppState, LIBRARY_CHANGED};

pub const SECRET_KEY: &str = "sync-secret";
pub const PASSPHRASE_KEY: &str = "sync-passphrase";
const SYNC_STATUS: &str = "sync-status";
const EVERY: Duration = Duration::from_secs(60);
const AFTER_EDIT: Duration = Duration::from_secs(4);
/// No passphrase shorter than this was ever accepted (new encrypted storage
/// needs `notter_core::sync::MIN_NEW_PASSPHRASE_CHARS`, checked when saving).
const MIN_PASSPHRASE_CHARS: usize = 8;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// "off", "idle", "syncing", "offline", "error", or "waiting" (for the
    /// user's answer to `question`; everything else keeps syncing meanwhile).
    pub state: &'static str,
    pub message: Option<String>,
    pub last_sync: Option<i64>,
    /// "Sync wants to delete N notes": those deletions wait for the answer
    /// (`sync_answer`). Kept while a later sync fails (say, offline).
    pub question: Option<DeleteQuestion>,
}

pub struct SyncManager {
    engine: Mutex<Option<Arc<SyncEngine>>>,
    status: Mutex<SyncStatus>,
    wake: Notify,
    edited: Notify,
}

/// One sync at a time in this process: the app's own, and anything that must
/// not run alongside one (moving the notes folder on Android).
static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Waits for a sync that's running, then keeps any other from starting until
/// the guard is dropped.
pub async fn hold() -> tokio::sync::MutexGuard<'static, ()> {
    RUNNING.lock().await
}

impl Default for SyncManager {
    fn default() -> Self {
        Self {
            engine: Mutex::new(None),
            status: Mutex::new(SyncStatus {
                state: "off",
                message: None,
                last_sync: None,
                question: None,
            }),
            wake: Notify::new(),
            edited: Notify::new(),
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
            endpoint: secure_address(need(&s.s3_endpoint, "endpoint")?)?,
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
            url: secure_address(need(&s.webdav_url, "server URL")?)?,
            username: s.webdav_username.trim().to_string(),
            password: secret.unwrap_or_default(),
        },
        _ => return Ok(None),
    };
    let passphrase = if s.encryption {
        let p = passphrase.unwrap_or_default();
        if p.chars().count() < MIN_PASSPHRASE_CHARS {
            return Err("Please enter an encryption passphrase of at least 12 characters.".into());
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

/// `url` unless it's plain `http://` to a server on the internet: that would send
/// the password and the notes unprotected. Plain http is fine for a server on
/// the user's own network (a NAS at 192.168.1.10, `nas.local`, this computer).
/// A user name or password inside the address is refused too: it would show
/// up in error messages and the log.
fn secure_address(url: String) -> Result<String, String> {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or("");
    let in_url = tauri::Url::parse(url.trim())
        .is_ok_and(|u| !u.username().is_empty() || u.password().is_some());
    if in_url || authority.contains('@') {
        return Err(
            "Put the user name and password in their own boxes, not in the address.".into(),
        );
    }
    let lower = url.trim_start().to_ascii_lowercase();
    if !lower.starts_with("http://") {
        return Ok(url);
    }
    let host = tauri::Url::parse(url.trim())
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
        })
        .unwrap_or_default();
    let local = match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => {
            ip.is_loopback()
                || (ip.segments()[0] & 0xfe00) == 0xfc00 // fc00::/7, local addresses
                || (ip.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10, link-local
        }
        Err(_) => {
            let name = host.trim_end_matches('.');
            !name.is_empty()
                && (name == "localhost"
                    || !name.contains('.')
                    || [".local", ".lan", ".home.arpa", ".internal", ".localhost"]
                        .iter()
                        .any(|end| name.ends_with(end)))
        }
    };
    if local {
        Ok(url)
    } else {
        Err("Please use an https:// address. Plain http:// would send your password and notes unprotected over the internet; it only works for a server on your own network (like http://192.168.1.10).".into())
    }
}

/// The same storage: then a saved password or key may be used for it. A
/// different address or account never gets the saved one (it might belong to
/// someone else).
pub fn same_server(a: &SyncSettings, b: &SyncSettings) -> bool {
    let t = |s: &str| s.trim().trim_end_matches('/').to_string();
    a.provider == b.provider
        && match a.provider.as_str() {
            "s3" => {
                t(&a.s3_endpoint) == t(&b.s3_endpoint)
                    && t(&a.s3_bucket) == t(&b.s3_bucket)
                    && t(&a.s3_access_key) == t(&b.s3_access_key)
            }
            "webdav" => {
                t(&a.webdav_url) == t(&b.webdav_url)
                    && t(&a.webdav_username) == t(&b.webdav_username)
            }
            _ => true,
        }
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

/// The text shown while sync waits for an answer.
fn waiting_message(q: &DeleteQuestion) -> String {
    let notes = if q.count == 1 {
        "1 note".to_string()
    } else {
        format!("{} notes", q.count)
    };
    format!("Sync is waiting for you: it wants to delete {notes}. Click to answer.")
}

/// Locks a mutex even if a panic poisoned it (the data is still usable here).
fn guard<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl SyncManager {
    pub fn status(&self) -> SyncStatus {
        guard(&self.status).clone()
    }

    fn set_status(
        &self,
        app: &AppHandle,
        state: &'static str,
        message: Option<String>,
        synced_now: bool,
    ) {
        self.update_status(app, |s| {
            s.state = state;
            s.message = message;
            if synced_now {
                s.last_sync = Some(now_ms());
            }
        });
    }

    fn update_status(&self, app: &AppHandle, f: impl FnOnce(&mut SyncStatus)) {
        let status = {
            let mut s = guard(&self.status);
            f(&mut s);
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
        // A new engine asks its own questions.
        guard(&self.status).question = None;
        let engine = match config {
            Ok(Some(cfg)) => Some(Arc::new(
                SyncEngine::new(cfg, state.data_dir.join("sync")).map_err(|e| e.to_string())?,
            )),
            Ok(None) => None,
            Err(e) => {
                *guard(&self.engine) = None;
                crate::background_sync::schedule(app, false);
                self.set_status(app, "error", Some(e.clone()), false);
                return Err(e);
            }
        };
        let on = engine.is_some();
        *guard(&self.engine) = engine;
        // Android: sync while Notter is closed too, only when sync is set up.
        crate::background_sync::schedule(app, on);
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

    /// The user's answer to "Sync wants to delete N notes" (`delete`: "Delete
    /// them", otherwise "Keep my notes"). Syncs right away to apply it.
    pub fn answer(&self, app: &AppHandle, token: &str, delete: bool) -> bool {
        let Some(engine) = guard(&self.engine).clone() else {
            return false;
        };
        let taken = engine.answer_deletions(token, delete);
        if taken {
            self.update_status(app, |s| {
                s.question = None;
                if s.state == "waiting" {
                    s.state = "idle";
                    s.message = None;
                }
            });
        }
        // Applies the answer, or (a stale question) asks the current one.
        self.kick();
        taken
    }

    /// Runs one sync now and waits for it.
    pub async fn run_once(&self, app: &AppHandle) -> Result<Option<SyncReport>, String> {
        let Some(engine) = guard(&self.engine).clone() else {
            return Ok(None);
        };
        let _one_at_a_time = hold().await;
        // Taken only now: the notes folder may have moved while this waited.
        let Ok(lib) = app.state::<AppState>().library() else {
            return Ok(None);
        };
        self.set_status(app, "syncing", None, false);
        // (`sync` never panics; a failure comes back as an error below, so the
        // background loop keeps running.)
        match engine.sync(&lib).await {
            Ok(report) => {
                let mut notes = Vec::new();
                if !report.conflicts.is_empty() {
                    notes.push(format!(
                        "Edited on two devices, both versions kept: {}",
                        report.conflicts.join(", ")
                    ));
                }
                if !report.left_out.is_empty() {
                    log::warn!(
                        "not synced, names the storage can't take: {:?}",
                        report.left_out
                    );
                    notes.push(format!(
                        "Not synced because of an unusual character in the name (rename to sync): {}",
                        report.left_out.join(", ")
                    ));
                }
                let message = (!notes.is_empty()).then(|| notes.join(" "));
                // Waiting for an answer isn't an error, and it doesn't make the
                // loop sync any more often: it asks again on the next round.
                let question = report.question.clone();
                self.update_status(app, |s| {
                    match &question {
                        Some(q) => {
                            s.state = "waiting";
                            s.message = Some(waiting_message(q));
                        }
                        None => {
                            s.state = "idle";
                            s.message = message;
                        }
                    }
                    s.question = question;
                    s.last_sync = Some(now_ms());
                });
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

/// "Sync wants to delete N notes": the user's answer (`delete`: "Delete them",
/// otherwise "Keep my notes"). `false` if that question isn't current any
/// more (a new one comes with the next sync, which starts right away).
#[tauri::command]
pub async fn sync_answer(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    delete: bool,
) -> Result<bool, String> {
    Ok(state.sync.answer(&app, &token, delete))
}

/// New encrypted storage needs a passphrase of at least 12 characters, while a
/// shorter one keeps working for storage already set up with it (by an older
/// version, whose minimum was 8). Checked when the settings are saved, so the
/// rule shows up right there; when the storage can't be reached now, sync
/// itself refuses to set up new storage with it.
pub async fn check_new_passphrase(
    app: &AppHandle,
    config: &SyncSettings,
    secret: Option<String>,
    passphrase: Option<String>,
) -> Result<(), String> {
    let Some(p) = passphrase.filter(|p| !p.is_empty()) else {
        return Ok(()); // keeps the saved one
    };
    if !config.encryption || p.chars().count() >= notter_core::sync::MIN_NEW_PASSPHRASE_CHARS {
        return Ok(());
    }
    let state = app.state::<AppState>();
    // The saved password only for the saved server (as in "Test Connection").
    let same = same_server(config, &state.settings().sync);
    let secret = secret
        .filter(|s| !s.is_empty())
        .or_else(|| same.then(|| secrets_of(app).get(SECRET_KEY)).flatten());
    // Other problems with the settings are reported when they're saved.
    let Ok(Some(cfg)) = build_config(config, "check", secret, Some(p)) else {
        return Ok(());
    };
    let dir = state.data_dir.join("sync-check");
    let Ok(engine) = SyncEngine::new(cfg, dir.clone()) else {
        return Ok(());
    };
    let result = engine.check_new_passphrase().await;
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Err(notter_core::Error::Invalid(m)) => Err(m),
        _ => Ok(()),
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
    match secret.filter(|s| !s.is_empty()) {
        Some(s) => secrets.set(SECRET_KEY, &s)?,
        // Another server or account: the saved password isn't for it.
        None if !same_server(&config, &state.settings().sync) => secrets.delete(SECRET_KEY),
        None => {}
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

#[cfg(test)]
mod tests {
    use super::{build_config, same_server, secure_address, waiting_message};
    use crate::settings::SyncSettings;
    use notter_core::sync::DeleteQuestion;

    #[test]
    fn waiting_for_an_answer_says_so_plainly() {
        let q = DeleteQuestion {
            count: 143,
            ..Default::default()
        };
        assert_eq!(
            waiting_message(&q),
            "Sync is waiting for you: it wants to delete 143 notes. Click to answer."
        );
        let one = DeleteQuestion {
            count: 1,
            ..Default::default()
        };
        assert!(waiting_message(&one).contains("delete 1 note."));
    }

    #[test]
    fn existing_passphrases_of_8_characters_still_load() {
        let s = SyncSettings {
            provider: "webdav".into(),
            webdav_url: "https://dav.example.com/notes".into(),
            encryption: true,
            ..Default::default()
        };
        // Set up with an older version (minimum 8): still accepted here; only
        // new encrypted storage needs 12 (checked when saving, and by sync).
        let cfg = build_config(&s, "Laptop", None, Some("eight ch".into()))
            .unwrap()
            .unwrap();
        assert_eq!(cfg.passphrase.as_deref(), Some("eight ch"));
        let e = build_config(&s, "Laptop", None, Some("seven c".into())).unwrap_err();
        assert!(e.contains("12 characters"), "{e}");
    }

    #[test]
    fn plain_http_only_on_the_home_network() {
        for ok in [
            "https://dav.example.com/notes",
            "http://192.168.1.10:8080/dav",
            "http://10.0.0.2",
            "http://127.0.0.1:5000",
            "http://[::1]/dav",
            "http://[fd00::5]/",
            "http://nas.local/dav",
            "http://nas/dav",
            "http://localhost:8080",
        ] {
            assert!(secure_address(ok.into()).is_ok(), "{ok}");
        }
        for no in [
            "http://dav.example.com",
            "http://8.8.8.8/dav",
            "HTTP://evil.example/x",
            "http://[2001:db8::1]/",
        ] {
            assert!(secure_address(no.into()).is_err(), "{no}");
        }
        // A user name or password in the address (it would end up in messages).
        for no in [
            "https://me:secret@dav.example.com/notes",
            "https://me@dav.example.com/notes",
            "http://me:secret@192.168.1.10/dav",
            "me:secret@dav.example.com",
        ] {
            let e = secure_address(no.into()).unwrap_err();
            assert!(e.contains("their own boxes"), "{no}: {e}");
        }
        // An @ further on is fine.
        assert!(
            secure_address("https://dav.example.com/remote.php/dav/files/me@example.com/".into())
                .is_ok()
        );
    }

    #[test]
    fn saved_password_only_for_the_same_server() {
        let dav = |url: &str, user: &str| SyncSettings {
            provider: "webdav".into(),
            webdav_url: url.into(),
            webdav_username: user.into(),
            ..Default::default()
        };
        assert!(same_server(
            &dav("https://a.example/dav/", "me"),
            &dav("https://a.example/dav", " me")
        ));
        assert!(!same_server(
            &dav("https://evil.example/dav", "me"),
            &dav("https://a.example/dav", "me")
        ));
        assert!(!same_server(
            &dav("https://a.example/dav", "you"),
            &dav("https://a.example/dav", "me")
        ));
        let s3 = SyncSettings {
            provider: "s3".into(),
            ..dav("https://a.example/dav", "me")
        };
        assert!(!same_server(&s3, &dav("https://a.example/dav", "me")));
    }
}
