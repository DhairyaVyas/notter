//! Android: sync while Notter is closed.
//!
//! Android runs Notter's sync job (gen/android/.../BackgroundSync.kt, the
//! framework's JobScheduler) about every 30 minutes when the phone is online
//! and its battery isn't low, also when Notter isn't open. The job calls in
//! here (`NotterNative.backgroundSync`) for one sync, made the way the app
//! makes it: its settings, sync settings and saved password and passphrase,
//! the notes folder (inside Notter or the visible one, see notes_place.rs),
//! the same sync state and version history. It hands back what the
//! home-screen widgets show and the reminders coming up (new ones may have
//! come from other devices); the job passes them on to Android.
//!
//! * Notter has started in this process: its own sync does it (one sync,
//!   waited for). Never two syncs at once: both go through `sync::hold`.
//! * "Sync wants to delete N notes": a background sync never answers it.
//!   Those deletions wait, and the app asks when it's opened.
//! * Sync off or not set up: nothing happens, and the job isn't even
//!   scheduled (`schedule`, from `SyncManager::configure`).

// Android runs the job; the rest is tested everywhere.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use notter_core::Library;
use notter_core::sync::{SyncEngine, SyncReport};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::settings::Settings;
use crate::state::AppState;

/// Notter's own runtime, once its start-up is done in this process.
static APP: OnceLock<AppHandle> = OnceLock::new();

/// Notter has started: from now on the job leaves syncing to it.
pub fn app_started(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

/// Turns the job on (sync is set up) or off, on Android (nothing elsewhere).
pub fn schedule(app: &AppHandle, on: bool) {
    #[cfg(target_os = "android")]
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let handle = app
                .state::<crate::mobile::NotterMobile<tauri::Wry>>()
                .0
                .clone();
            let args = serde_json::json!({ "on": on });
            if let Err(e) = handle
                .run_mobile_plugin_async::<serde_json::Value>("setBackgroundSync", args)
                .await
            {
                log::warn!("couldn't turn the background sync on/off ({on}): {e}");
            }
        });
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, on);
}

/// Settings > Sync on Android: how the background sync is doing.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BackgroundSyncStatus {
    /// There is one (Android; computers sync from the tray or menu bar).
    supported: bool,
    /// Android has the job (sync is set up).
    scheduled: bool,
    /// When it last ran, milliseconds since 1970 (0: not yet).
    last_run: i64,
    /// It synced then (else `message` says why not).
    ran: bool,
    message: String,
    /// Android doesn't hold Notter back in the background to save battery.
    unrestricted: bool,
}

#[cfg(target_os = "android")]
async fn ask_phone(app: &AppHandle, command: &str) -> Result<BackgroundSyncStatus, String> {
    let handle = app
        .state::<crate::mobile::NotterMobile<tauri::Wry>>()
        .0
        .clone();
    let mut status: BackgroundSyncStatus = handle
        .run_mobile_plugin_async(command, ())
        .await
        .map_err(|e| e.to_string())?;
    status.supported = true;
    Ok(status)
}

#[tauri::command]
pub async fn background_sync_status(app: AppHandle) -> Result<BackgroundSyncStatus, String> {
    #[cfg(target_os = "android")]
    {
        ask_phone(&app, "backgroundSyncStatus").await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(BackgroundSyncStatus::default())
    }
}

/// Asks Android to let the background sync run without holding it back.
#[tauri::command]
pub async fn allow_background_sync(app: AppHandle) -> Result<BackgroundSyncStatus, String> {
    #[cfg(target_os = "android")]
    {
        ask_phone(&app, "allowBackgroundSync").await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("Only phones sync in the background this way.".into())
    }
}

/// What the job asked for (from Kotlin, so checked before use).
#[derive(Debug, PartialEq)]
struct Job {
    /// The app's data folder (`app_data_dir`).
    data_dir: PathBuf,
    /// The app's id in its config: saved passwords are kept under it.
    identifier: String,
    /// "All files access" (for a visible notes folder).
    access: bool,
    /// Notter's screen has started in this process: its runtime is there (or coming).
    app_started: bool,
    /// Folders the notes list widgets show.
    folders: Vec<String>,
}

/// At most this many widget folders are filled in.
const MAX_FOLDERS: usize = 50;
/// How long the job waits for Notter's own start-up to finish.
const WAIT_FOR_APP: Duration = Duration::from_secs(30);

fn job(
    data_dir: &str,
    identifier: &str,
    access: bool,
    app_started: bool,
    folders: &str,
) -> Result<Job, String> {
    let plain_dir = data_dir.starts_with('/')
        && data_dir.len() < 1024
        && !data_dir.contains('\0')
        && data_dir.split('/').all(|p| p != "..");
    if !plain_dir {
        return Err("The job's data folder isn't usable.".into());
    }
    let id_ok = !identifier.is_empty()
        && identifier.len() <= 200
        && identifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !id_ok {
        return Err("The job's app id isn't usable.".into());
    }
    let folders = serde_json::from_str::<Vec<String>>(folders)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| !f.is_empty() && f.len() <= 1000 && !f.contains('\0'))
        .take(MAX_FOLDERS)
        .collect();
    Ok(Job {
        data_dir: PathBuf::from(data_dir),
        identifier: identifier.into(),
        access,
        app_started,
        folders,
    })
}

/// What the job hands to Android afterwards.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    /// A sync ran (else `message` says why not).
    ran: bool,
    message: Option<String>,
    /// What the notes list widgets show now (JSON text for Widgets.kt).
    widgets: Option<String>,
    /// The reminders coming up (they replace the alarms set before).
    alarms: Option<Vec<crate::reminders::Alarm>>,
    /// What the countdown and Today widgets show (JSON text, see reminders::agenda_json).
    agenda: Option<String>,
    /// Reminder notifications are on (off: the phone forgets snoozed ones too).
    reminders_on: bool,
}

fn not_run(why: impl Into<String>) -> Outcome {
    Outcome {
        message: Some(why.into()),
        ..Default::default()
    }
}

fn run(job: Job) -> Outcome {
    if job.app_started {
        // Notter's own runtime is (being) started in this process: it syncs.
        let deadline = Instant::now() + WAIT_FOR_APP;
        let app = loop {
            if let Some(app) = APP.get() {
                break app.clone();
            }
            if Instant::now() > deadline {
                return not_run("Notter is still starting.");
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        return tauri::async_runtime::block_on(with_app(&app, &job.folders));
    }
    standalone(&job)
}

/// The app's own sync (as "Sync now", waited for).
async fn with_app(app: &AppHandle, folders: &[String]) -> Outcome {
    let state = app.state::<AppState>();
    let report = match state.sync.run_once(app).await {
        Ok(Some(r)) => r,
        Ok(None) => return not_run("Sync is off, or no notes folder is open."),
        Err(e) => return not_run(e),
    };
    let Ok(lib) = state.library() else {
        return not_run("No notes folder is open.");
    };
    let l = lib.lock().unwrap_or_else(|e| e.into_inner());
    finish(&report, &l, &state.settings(), folders, &state.data_dir)
}

/// One sync without the app: what the app would do, from its saved settings.
fn standalone(job: &Job) -> Outcome {
    if !job.data_dir.is_dir() {
        return not_run("Notter hasn't been set up on this phone yet.");
    }
    let settings = Settings::load(&job.data_dir);
    // Off: the saved password isn't even looked at.
    if !matches!(settings.sync.provider.as_str(), "s3" | "webdav") {
        return not_run("Sync is off.");
    }
    let secrets = crate::secrets::Secrets::new(&job.identifier, &job.data_dir);
    let config = match crate::sync::build_config(
        &settings.sync,
        &settings.device_name,
        secrets.get(crate::sync::SECRET_KEY),
        secrets.get(crate::sync::PASSPHRASE_KEY),
    ) {
        Ok(Some(c)) => c,
        Ok(None) => return not_run("Sync is off."),
        Err(e) => return not_run(e),
    };
    let Some(folder) = crate::notes_place::job_folder(&job.data_dir, &settings, job.access) else {
        return not_run("Notter can't open the notes folder now (see Settings > General).");
    };
    tauri::async_runtime::block_on(async {
        // Never alongside another sync (Notter may start meanwhile).
        let _one = crate::sync::hold().await;
        let index = crate::state::index_path_for(&job.data_dir, &folder);
        let mut lib = match Library::open(&folder, &index) {
            Ok(l) => l,
            Err(e) => return not_run(e.to_string()),
        };
        // Versions of notes changed by sync are kept, as in the app.
        match notter_core::HistoryStore::open_for_folder(&job.data_dir.join("history"), &folder) {
            Ok(h) => lib.set_history(Some(h)),
            Err(e) => log::warn!("version history unavailable: {e}"),
        }
        let lib = Mutex::new(lib);
        let engine = match SyncEngine::new(config, job.data_dir.join("sync")) {
            Ok(e) => e,
            Err(e) => return not_run(e.to_string()),
        };
        // A question ("Sync wants to delete N notes") stays unanswered: the
        // engine leaves those deletions for the app, which asks.
        match engine.sync(&lib).await {
            Ok(report) => {
                let l = lib.lock().unwrap_or_else(|e| e.into_inner());
                finish(&report, &l, &settings, &job.folders, &job.data_dir)
            }
            Err(e) => not_run(e.to_string()),
        }
    })
}

fn finish(
    report: &SyncReport,
    lib: &Library,
    settings: &Settings,
    folders: &[String],
    data_dir: &std::path::Path,
) -> Outcome {
    let mut message = format!("{} sent, {} received", report.uploaded, report.downloaded);
    if let Some(q) = &report.question {
        message.push_str(&format!(
            "; {} deletions wait for the app's question",
            q.count
        ));
    }
    let widgets =
        crate::widgets::widget_data(lib.metas(), lib.folders(), folders, &lib.hidden_folders());
    Outcome {
        ran: true,
        message: Some(message),
        widgets: Some(widgets.to_string()),
        alarms: Some(crate::reminders::alarms_in(
            crate::reminders::Wanted::of(settings),
            lib,
            data_dir,
        )),
        agenda: Some(crate::reminders::agenda_json(lib)),
        reminders_on: settings.reminder_notifications,
    }
}

// ---- the job's way in (NotterNative in BackgroundSync.kt) ---------------------------

#[cfg(target_os = "android")]
mod jni_entry {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::OnceLock;

    use jni::JNIEnv;
    use jni::objects::{GlobalRef, JClass, JObject, JString};
    use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jstring};

    /// The app's context, kept for the secure store.
    static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();

    /// Hands the Android context back however `prepare` ends: Notter's own
    /// start-up sets it again, and may only do that while it's free.
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            unsafe { ndk_context::release_android_context() };
        }
    }

    fn prepare(env: &mut JNIEnv, context: &JObject) -> Option<bool> {
        if crate::secrets::store_ready() {
            return Some(true);
        }
        if CONTEXT.get().is_none() {
            let global = env.new_global_ref(context).ok()?;
            let _ = CONTEXT.set(global);
        }
        let context = CONTEXT.get()?;
        let vm = env.get_java_vm().ok()?;
        unsafe {
            ndk_context::initialize_android_context(
                vm.get_java_vm_pointer().cast(),
                context.as_obj().as_raw().cast(),
            )
        };
        let _release = Release;
        Some(crate::secrets::init_store())
    }

    /// `NotterNative.prepare(context)`: sets up the secure store (saved sync
    /// password and passphrase), which needs the Android context, for a sync
    /// without Notter's screen. BackgroundSync.kt calls it only while Notter
    /// hasn't started in this process (Notter's start-up sets the context up
    /// itself, and only once).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_dhairyavyas_notter_NotterNative_prepare(
        mut env: JNIEnv,
        _class: JClass,
        context: JObject,
    ) -> jboolean {
        match catch_unwind(AssertUnwindSafe(|| prepare(&mut env, &context))) {
            Ok(Some(true)) => JNI_TRUE,
            _ => JNI_FALSE,
        }
    }

    /// `NotterNative.backgroundSync(dataDir, identifier, access, appStarted,
    /// folders)`: one sync; returns the outcome as JSON (see `Outcome`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_dhairyavyas_notter_NotterNative_backgroundSync(
        mut env: JNIEnv,
        _class: JClass,
        data_dir: JString,
        identifier: JString,
        access: jboolean,
        app_started: jboolean,
        folders: JString,
    ) -> jstring {
        let mut text =
            |s: &JString| -> String { env.get_string(s).map(|s| s.into()).unwrap_or_default() };
        let (data_dir, identifier, folders) = (text(&data_dir), text(&identifier), text(&folders));
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            match super::job(
                &data_dir,
                &identifier,
                access != 0,
                app_started != 0,
                &folders,
            ) {
                Ok(job) => super::run(job),
                Err(e) => super::not_run(e),
            }
        }))
        .unwrap_or_else(|_| {
            super::not_run("The background sync stopped because of an unexpected problem.")
        });
        let json = serde_json::to_string(&outcome).unwrap_or_else(|_| "{}".into());
        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_job_asks_for_is_checked() {
        let j = job(
            "/data/user/0/io.github.dhairyavyas.notter",
            "io.github.dhairyavyas.notter",
            true,
            false,
            r#"["Work", "", "Home/Kids"]"#,
        )
        .unwrap();
        assert_eq!(
            j.data_dir,
            PathBuf::from("/data/user/0/io.github.dhairyavyas.notter")
        );
        assert_eq!(j.folders, ["Work", "Home/Kids"]);
        assert!(j.access && !j.app_started);
        // Anything odd from the other side is refused or dropped.
        for dir in ["relative/dir", "/data/../etc", "", "/data/\0x"] {
            assert!(job(dir, "a.b", false, false, "[]").is_err(), "{dir}");
        }
        for id in ["", "a b", "a/b", "ä", &"x".repeat(201)] {
            assert!(job("/data", id, false, false, "[]").is_err(), "{id}");
        }
        assert!(
            job("/data", "a.b", false, false, "not json")
                .unwrap()
                .folders
                .is_empty()
        );
        let many = serde_json::to_string(&vec!["F"; 80]).unwrap();
        assert_eq!(
            job("/data", "a.b", false, false, &many)
                .unwrap()
                .folders
                .len(),
            MAX_FOLDERS
        );
    }

    #[test]
    fn without_sync_set_up_nothing_happens() {
        let dir = std::env::temp_dir().join(format!("notter-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = run(Job {
            data_dir: dir.clone(),
            identifier: "io.example.test".into(),
            access: false,
            app_started: false,
            folders: vec![],
        });
        assert!(!out.ran);
        assert_eq!(out.message.as_deref(), Some("Sync is off."));
        assert!(!dir.join("notes").exists(), "no notes folder made");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_outcome_is_what_the_job_reads() {
        let v = serde_json::to_value(not_run("Sync is off.")).unwrap();
        assert_eq!(
            v,
            serde_json::json!({ "ran": false, "message": "Sync is off.", "widgets": null, "alarms": null, "agenda": null, "remindersOn": false })
        );
    }
}
