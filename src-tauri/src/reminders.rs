//! Reminder notifications (the `⏰ 2026-12-01 09:00` lines in notes, see
//! notter_core::reminders).
//!
//! * Desktop: a background task sleeps until the next reminder is due (or the
//!   notes change) and shows it as a system notification with
//!   tauri-plugin-notification. That works while Notter runs, and it keeps
//!   running in the tray by default. Reminders that went off while it wasn't
//!   running, or came by sync after their time, are shown once later (if at
//!   most a day old, see notter_core::reminders::Planner). What was shown is
//!   remembered in `<app data>/reminders.json` (never synced: each device
//!   notifies on its own). Clicking a notification opens its note.
//! * Android: the phone shows them itself, also when Notter is closed or the
//!   phone sleeps. The reminders coming up are handed to NotterPlugin.kt
//!   (gen/android/.../Reminders.kt), which keeps them and sets exact alarms;
//!   they're handed over again after start, edits and sync (also the
//!   background sync). Ones the phone only got after their time (sync) are
//!   handed over once with that time, and it shows them right away as missed.
//!   What was handed over is remembered in the same `reminders.json`. Tapping
//!   a notification opens its note (`take_reminder_tap`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{Local, NaiveDateTime};
use notter_core::reminders::{NotifyLog, Planner, Reminder};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::state::AppState;

/// Desktop: a notification was clicked; the payload is the note's id.
#[cfg_attr(mobile, allow(dead_code))]
pub const OPEN_NOTE_EVENT: &str = "open-note";
/// Android: a notification was tapped while Notter runs (call `take_reminder_tap`).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const REMINDER_TAP_EVENT: &str = "reminder-tapped";

/// What this device remembers about the notifications it showed.
const LOG_FILE: &str = "reminders.json";
/// Look again at least this often (the computer may sleep, its clock change).
const RECHECK: Duration = Duration::from_secs(60);
/// After the notes change, wait for this quiet moment before planning again.
const SETTLE: Duration = Duration::from_millis(1500);
/// Android: at most this many reminders are handed to the phone at a time.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const MAX_ALARMS: usize = 200;

#[derive(Default)]
pub struct Reminders {
    wake: Notify,
    /// The notes folder was scanned since start (reminders changed while
    /// Notter was closed are known): missed ones can be worked out.
    ready: AtomicBool,
    ready_wake: Notify,
}

impl Reminders {
    /// Reminders may have changed (notes edited, scanned or synced, a setting).
    pub fn kick(&self) {
        self.wake.notify_one();
    }

    /// The first scan of the notes folder is done.
    pub fn scanned(&self) {
        self.ready.store(true, Ordering::SeqCst);
        self.ready_wake.notify_one();
        self.wake.notify_one();
    }

    async fn wait_until_scanned(&self) {
        while !self.ready.load(Ordering::SeqCst) {
            tokio::select! {
                _ = self.ready_wake.notified() => {}
                // No notes folder yet (first run): carry on, a kick follows later.
                _ = tokio::time::sleep(Duration::from_secs(30)) => break,
            }
        }
    }
}

fn now_local() -> NaiveDateTime {
    Local::now().naive_local()
}

/// A stable notification id for a note's reminders at one time.
fn notification_id(key: &str) -> i32 {
    // FNV-1a, kept positive.
    let mut h: u32 = 0x811c_9dc5;
    for b in key.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    (h & 0x7fff_ffff) as i32
}

/// "Tue 1 Dec, 9:00".
fn when(t: NaiveDateTime) -> String {
    t.format("%a %-d %b, %-H:%M").to_string()
}

/// The notification's title and text.
/// Text for a notification service that reads markup (`<b>`, `<a href>`): shown
/// as written, never as markup.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn plain_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn notification_text(
    title: &str,
    texts: &[String],
    due: NaiveDateTime,
    missed: bool,
) -> (String, String) {
    let title = if title.trim().is_empty() {
        "Reminder".to_string()
    } else {
        title.to_string()
    };
    let lines: Vec<&str> = texts
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .take(5)
        .collect();
    let mut body = if lines.is_empty() {
        format!("⏰ {}", when(due))
    } else {
        lines.join("\n")
    };
    if missed {
        body.push_str(&format!("\nMissed: it was due {}", when(due)));
    }
    (title, body)
}

fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOG_FILE)
}

fn load_log(data_dir: &Path) -> NotifyLog {
    std::fs::read_to_string(log_path(data_dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_log(data_dir: &Path, log: &NotifyLog) {
    let json = serde_json::to_string_pretty(log).unwrap_or_default();
    if let Err(e) = notter_core::library::atomic_write(&log_path(data_dir), json.as_bytes()) {
        log::warn!("couldn't save the reminder log: {e}");
    }
}

/// Starts showing reminders (desktop) or handing them to the phone (Android).
pub fn start(app: AppHandle) {
    #[cfg(desktop)]
    desktop::setup(&app);
    tauri::async_runtime::spawn(async move {
        let mgr = app.state::<AppState>().reminders.clone();
        mgr.wait_until_scanned().await;
        #[cfg(desktop)]
        desktop::run(app, mgr).await;
        #[cfg(target_os = "android")]
        android::run(app, mgr).await;
        #[cfg(target_os = "ios")]
        let _ = (app, mgr);
    });
}

/// After a kick, waits until things are quiet for a moment.
async fn settle(mgr: &Reminders) {
    loop {
        tokio::select! {
            _ = mgr.wake.notified() => continue,
            _ = tokio::time::sleep(SETTLE) => break,
        }
    }
}

/// Reminders not ticked off that go off from `from` to `to`, and the time of
/// the next one after `to`. Empty without a notes folder.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn due_and_next(
    state: &AppState,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> (Vec<Reminder>, Option<NaiveDateTime>) {
    let Ok(lib) = state.library() else {
        return (Vec::new(), None);
    };
    let Ok(l) = lib.lock() else {
        return (Vec::new(), None);
    };
    due_in(&l, from, to)
}

/// [`due_and_next`] for a library at hand.
fn due_in(
    l: &notter_core::Library,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> (Vec<Reminder>, Option<NaiveDateTime>) {
    let due = l.reminders_due(from, to).unwrap_or_else(|e| {
        log::warn!("couldn't read reminders: {e}");
        Vec::new()
    });
    let next = l.next_reminder_after(to).ok().flatten();
    (due, next)
}

// ---- Android's alarms -----------------------------------------------------------------

/// Android: one alarm, the notification for a note's reminders at one time
/// (ReminderAlarms in gen/android/.../Reminders.kt).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Debug, Serialize, PartialEq)]
pub struct Alarm {
    id: i32,
    /// Milliseconds since 1970 (UTC).
    at: i64,
    title: String,
    body: String,
    note: String,
}

/// The local time as an instant (a time skipped by a clock change: an hour later).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn epoch_ms(t: NaiveDateTime) -> Option<i64> {
    use chrono::TimeZone;
    Local
        .from_local_datetime(&t)
        .earliest()
        .or_else(|| {
            Local
                .from_local_datetime(&(t + chrono::Duration::hours(1)))
                .earliest()
        })
        .map(|d| d.timestamp_millis())
}

/// Android: what to hand to the phone now (as alarms, one per note and time):
/// the reminders coming up, and once each, those it got only after they went
/// off (sync), with their time in the past, which it shows right away. None
/// when reminder notifications are off. Also used by the background sync
/// (background_sync.rs), without the app: `data_dir` keeps what was handed over.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn alarms_in(enabled: bool, lib: &notter_core::Library, data_dir: &Path) -> Vec<Alarm> {
    // The app and the background sync may ask at once (same process).
    static HANDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = HANDING.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_local();
    let mut planner = Planner::new(load_log(data_dir), now);
    let alarms = plan_alarms(enabled, lib, &mut planner, now);
    save_log(data_dir, planner.log());
    alarms
}

/// [`alarms_in`] with the log at hand.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn plan_alarms(
    enabled: bool,
    lib: &notter_core::Library,
    planner: &mut Planner,
    now: NaiveDateTime,
) -> Vec<Alarm> {
    if !enabled {
        planner.skip(now);
        return Vec::new();
    }
    let (went_off, _) = due_in(lib, planner.window_start(now), now);
    let late = planner.take(&went_off, now);
    let far = now + chrono::Duration::days(366 * 100);
    let (coming, _) = due_in(lib, now, far);
    let mut coming = notter_core::reminders::upcoming(&coming, now);
    coming.truncate(MAX_ALARMS);
    planner.remember(&coming, now);
    late.iter()
        .chain(&coming)
        .filter_map(|a| {
            let (title, body) = notification_text(&a.title, &a.texts, a.due, a.missed);
            Some(Alarm {
                id: notification_id(&a.key()),
                at: epoch_ms(a.due)?,
                title,
                body,
                note: a.note.clone(),
            })
        })
        .collect()
}

// ---- desktop: show them while Notter runs ---------------------------------------

#[cfg(desktop)]
mod desktop {
    use std::time::Instant;

    use notter_core::reminders::Alert;

    use tauri::{AppHandle, Emitter, Manager};
    use tauri_plugin_notification::NotificationExt;

    use super::*;

    /// Save the log at least this often while nothing is shown (it says up
    /// to when reminders were looked at).
    const SAVE_EVERY: Duration = Duration::from_secs(10 * 60);

    pub fn setup(app: &AppHandle) {
        #[cfg(windows)]
        register_app_id(app);
        // A click on a notification opens Notter at its note (while the
        // notification is on screen; Windows doesn't report clicks in its
        // notification centre to an app that isn't packaged).
        let handle = app.clone();
        let _ = app.notification().on_action(move |performed| {
            if performed.action_id() != "tap" {
                return;
            }
            let note = performed
                .notification()
                .and_then(|n| n.extra().get("noteId").and_then(|v| v.as_str()))
                .map(str::to_string);
            crate::background::show_main(&handle);
            if let Some(id) = note {
                let _ = handle.emit(OPEN_NOTE_EVENT, id);
            }
        });
    }

    pub async fn run(app: AppHandle, mgr: std::sync::Arc<Reminders>) {
        let data_dir = app.state::<AppState>().data_dir.clone();
        let mut planner = Planner::new(load_log(&data_dir), now_local());
        let mut saved = Instant::now();
        loop {
            let next = pass(&app, &mut planner, &data_dir, &mut saved);
            let wait = notter_core::reminders::wait_until_next(next, now_local(), RECHECK);
            match wait {
                Some(wait) => {
                    tokio::select! {
                        _ = mgr.wake.notified() => settle(&mgr).await,
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
                None => {
                    mgr.wake.notified().await;
                    settle(&mgr).await;
                }
            }
        }
    }

    /// Shows what went off since the last pass. Returns when the next reminder goes off.
    fn pass(
        app: &AppHandle,
        planner: &mut Planner,
        data_dir: &Path,
        saved: &mut Instant,
    ) -> Option<NaiveDateTime> {
        let state = app.state::<AppState>();
        let now = now_local();
        let (due, next) = due_and_next(&state, planner.window_start(now), now);
        let alerts = if state.settings().reminder_notifications {
            planner.take(&due, now)
        } else {
            planner.skip(now);
            Vec::new()
        };
        for a in &alerts {
            show(app, a);
        }
        if !alerts.is_empty() || saved.elapsed() >= SAVE_EVERY {
            save_log(data_dir, planner.log());
            *saved = Instant::now();
        }
        next
    }

    fn show(app: &AppHandle, a: &Alert) {
        let (title, body) = notification_text(&a.title, &a.texts, a.due, a.missed);
        // Some Linux notification services (KDE, Xfce) read the text as markup
        // and make links clickable: a note's text is shown as written.
        #[cfg(target_os = "linux")]
        let body = super::plain_markup(&body);
        let shown = app
            .notification()
            .builder()
            .id(notification_id(&a.key()))
            .title(title)
            .body(body)
            .extra("noteId", &a.note)
            .show();
        if let Err(e) = shown {
            log::warn!("couldn't show a reminder: {e}");
        }
    }

    /// Windows shows notifications ("toasts") only for apps it knows by their
    /// AppUserModelID. The installer's Start-menu shortcut registers it; a copy
    /// started without installing (like Notter Dev) isn't. Registering the id
    /// under HKCU\Software\Classes\AppUserModelId (Microsoft's way for apps
    /// without a package) makes them show either way, with Notter's name and
    /// icon. Per user, no admin rights needed.
    #[cfg(windows)]
    fn register_app_id(app: &AppHandle) {
        let id = &app.config().identifier;
        let icon_png: &[u8] = if id.ends_with(".dev") {
            include_bytes!("../icons/dev/128x128.png")
        } else {
            include_bytes!("../icons/128x128.png")
        };
        let data_dir = app.state::<AppState>().data_dir.clone();
        let icon = data_dir.join("notification-icon.png");
        if std::fs::read(&icon).ok().as_deref() != Some(icon_png)
            && let Err(e) = std::fs::write(&icon, icon_png)
        {
            log::warn!("couldn't save the notification icon: {e}");
        }
        let name = app.package_info().name.clone();
        let written = windows_registry::CURRENT_USER
            .create(format!(r"Software\Classes\AppUserModelId\{id}"))
            .and_then(|k| {
                k.set_string("DisplayName", &name)?;
                k.set_string("IconUri", icon.to_string_lossy().as_ref())
            });
        if let Err(e) = written {
            log::warn!("couldn't register Notter for notifications: {e}");
        }
    }
}

// ---- Android: hand them to the phone ------------------------------------------------

#[cfg(target_os = "android")]
mod android {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, Emitter, Manager};

    use super::*;

    fn handle(app: &AppHandle) -> tauri::plugin::PluginHandle<tauri::Wry> {
        app.state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone()
    }

    /// The reminders to hand over, as alarms (one per note and time).
    fn alarms(app: &AppHandle) -> Vec<Alarm> {
        let state = app.state::<AppState>();
        let enabled = state.settings().reminder_notifications;
        let Ok(lib) = state.library() else {
            return Vec::new();
        };
        let Ok(l) = lib.lock() else {
            return Vec::new();
        };
        alarms_in(enabled, &l, &state.data_dir)
    }

    pub async fn run(app: AppHandle, mgr: std::sync::Arc<Reminders>) {
        listen_for_taps(&app).await;
        let mut last: Option<Vec<Alarm>> = None;
        loop {
            let next = alarms(&app);
            if last.as_ref() != Some(&next) {
                let args = serde_json::json!({ "alarms": next });
                match handle(&app)
                    .run_mobile_plugin_async::<serde_json::Value>("scheduleReminders", args)
                    .await
                {
                    Ok(_) => last = Some(next),
                    Err(e) => log::warn!("couldn't schedule reminders: {e}"),
                }
            }
            mgr.wake.notified().await;
            settle(&mgr).await;
        }
    }

    /// Asks NotterPlugin (once) to say when a notification is tapped while
    /// Notter runs; the UI then calls `take_reminder_tap`.
    async fn listen_for_taps(app: &AppHandle) {
        static LISTENING: AtomicBool = AtomicBool::new(false);
        if LISTENING.swap(true, Ordering::SeqCst) {
            return;
        }
        let emitter = app.clone();
        let channel = tauri::ipc::Channel::<serde_json::Value>::new(move |_| {
            let _ = emitter.emit(REMINDER_TAP_EVENT, ());
            Ok(())
        });
        let args = serde_json::json!({ "event": "reminder", "handler": channel });
        if let Err(e) = handle(app)
            .run_mobile_plugin_async::<serde_json::Value>("registerListener", args)
            .await
        {
            log::warn!("can't listen for tapped reminders: {e}");
            LISTENING.store(false, Ordering::SeqCst);
        }
    }

    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    pub struct Tapped {
        pub note: Option<String>,
    }

    pub async fn take_tap(app: &AppHandle) -> Result<Option<String>, String> {
        let t: Tapped = handle(app)
            .run_mobile_plugin_async("takeReminderTap", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(t.note)
    }

    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    pub struct Permission {
        pub granted: bool,
    }

    pub async fn permission(app: &AppHandle, request: bool) -> Result<bool, String> {
        let p: Permission = handle(app)
            .run_mobile_plugin_async(
                "notificationPermission",
                serde_json::json!({ "request": request }),
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(p.granted)
    }

    pub async fn open_settings(app: &AppHandle) -> Result<(), String> {
        handle(app)
            .run_mobile_plugin_async::<serde_json::Value>("openNotificationSettings", ())
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

// ---- commands ------------------------------------------------------------------------

/// Reminders not ticked off yet, soonest first (the sidebar's Reminders list).
#[tauri::command]
pub async fn list_reminders(state: tauri::State<'_, AppState>) -> Result<Vec<Reminder>, String> {
    let lib = state.library()?;
    let l = lib.lock().map_err(|e| e.to_string())?;
    l.reminders().map_err(|e| e.to_string())
}

/// Whether reminders can pop up on this device.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPermission {
    /// Notifications are allowed (always on desktop: Windows, macOS and
    /// Linux let apps notify; the user can turn them off in the system
    /// settings, which apps can't see).
    pub granted: bool,
    /// Android: the system's notification settings for Notter can be opened.
    pub can_open_settings: bool,
}

/// Android: asks for the notification permission (Android 13+) when
/// `request` and it isn't granted yet; Android shows its question at most
/// twice, then the user has to allow it in the system settings.
#[tauri::command]
pub async fn reminder_permission(
    app: AppHandle,
    request: bool,
) -> Result<NotificationPermission, String> {
    #[cfg(target_os = "android")]
    {
        let granted = android::permission(&app, request).await?;
        Ok(NotificationPermission {
            granted,
            can_open_settings: true,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, request);
        Ok(NotificationPermission {
            granted: true,
            can_open_settings: false,
        })
    }
}

/// Android: opens the system's notification settings for Notter.
#[tauri::command]
pub async fn open_notification_settings(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android::open_settings(&app).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("Notification settings can only be opened from here on Android.".into())
    }
}

/// Android: the note of the reminder notification tapped since the last call.
#[tauri::command]
pub async fn take_reminder_tap(app: AppHandle) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        android::take_tap(&app).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    /// A notes folder with `(file, changed at, body)` notes.
    fn library(name: &str, notes: &[(&str, &str, &str)]) -> (PathBuf, notter_core::Library) {
        let dir = std::env::temp_dir().join(format!("notter-rem-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("notes");
        std::fs::create_dir_all(&folder).unwrap();
        for (file, changed, body) in notes {
            let ms = epoch_ms(NaiveDateTime::parse_from_str(changed, "%Y-%m-%d %H:%M:%S").unwrap())
                .unwrap();
            let t = notter_core::note::format_time(ms);
            let text = format!("---\nid: {file}\ncreated: {t}\nupdated: {t}\n---\n{body}\n");
            std::fs::write(folder.join(format!("{file}.md")), text).unwrap();
        }
        let mut lib = notter_core::Library::open(&folder, &dir.join("index.db")).unwrap();
        lib.rescan().unwrap();
        (dir, lib)
    }

    #[test]
    fn a_phone_gets_the_ones_coming_up_and_once_those_that_came_late() {
        let (dir, lib) = library(
            "late",
            &[
                (
                    "cpo",
                    "2026-12-01 13:10:00",
                    "# CPO\n- [ ] Review the plan ⏰ 2026-12-01 14:00",
                ),
                (
                    "past",
                    "2026-12-01 14:20:00",
                    "# Log\n- [ ] Written late ⏰ 2026-12-01 14:00",
                ),
                (
                    "soon",
                    "2026-12-01 13:00:00",
                    "# Later\n- [ ] Call ⏰ 2026-12-01 18:00",
                ),
                (
                    "done",
                    "2026-12-01 13:00:00",
                    "# Done\n- [x] Ticked ⏰ 2026-12-01 14:00",
                ),
            ],
        );
        // The phone has been looking since noon; at 14:30 sync brought these.
        let mut planner = Planner::new(NotifyLog::default(), at("2026-12-01 12:00"));
        let now = at("2026-12-01 14:30");
        let alarms = plan_alarms(true, &lib, &mut planner, now);
        let got: Vec<(&str, &str)> = alarms
            .iter()
            .map(|a| (a.note.as_str(), a.body.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "cpo",
                    "Review the plan\nMissed: it was due Tue 1 Dec, 14:00"
                ),
                ("soon", "Call"),
            ]
        );
        assert_eq!(alarms[0].at, epoch_ms(at("2026-12-01 14:00")).unwrap());
        // Handed over once: next time only the one coming up.
        let again = plan_alarms(true, &lib, &mut planner, at("2026-12-01 14:31"));
        assert_eq!(
            again.iter().map(|a| a.note.as_str()).collect::<Vec<_>>(),
            ["soon"]
        );
        // 18:00 came and the phone's alarm showed it: not again as missed.
        assert!(plan_alarms(true, &lib, &mut planner, at("2026-12-01 18:05")).is_empty());
        // Notifications off: nothing, and nothing from meanwhile later.
        assert!(plan_alarms(false, &lib, &mut planner, at("2026-12-01 18:06")).is_empty());
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn markup_in_notes_is_shown_as_written() {
        assert_eq!(
            plain_markup(r#"<a href="https://x">Sync & sign in</a>"#),
            r#"&lt;a href="https://x"&gt;Sync &amp; sign in&lt;/a&gt;"#
        );
    }

    #[test]
    fn notification_texts() {
        let due = at("2026-12-01 09:05");
        assert_eq!(
            notification_text("Errands", &["Call the dentist".into()], due, false),
            ("Errands".into(), "Call the dentist".into())
        );
        assert_eq!(
            notification_text("", &["".into()], due, false),
            ("Reminder".into(), "⏰ Tue 1 Dec, 9:05".into())
        );
        assert_eq!(
            notification_text("Errands", &["a".into(), " b ".into()], due, true).1,
            "a\nb\nMissed: it was due Tue 1 Dec, 9:05"
        );
    }

    #[test]
    fn notification_ids_are_stable_and_positive() {
        let a = notification_id("01ABC|2026-12-01 09:00");
        assert_eq!(a, notification_id("01ABC|2026-12-01 09:00"));
        assert_ne!(a, notification_id("01ABC|2026-12-01 09:01"));
        assert!(a >= 0);
    }

    #[test]
    fn the_log_survives_a_bad_file() {
        let tmp = std::env::temp_dir().join(format!("notter-reminders-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(log_path(&tmp), "not json").unwrap();
        assert_eq!(load_log(&tmp), NotifyLog::default());
        let log = NotifyLog {
            checked: Some("2026-12-01 09:00:00".into()),
            ..Default::default()
        };
        save_log(&tmp, &log);
        assert_eq!(load_log(&tmp), log);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
