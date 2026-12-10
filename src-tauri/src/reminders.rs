//! Reminder notifications (the `⏰ 2026-12-01 09:00` lines in notes, see
//! notter_core::reminders), also for countdowns reaching zero (`⏳`, unless
//! turned off) and for each time of a repeating reminder.
//!
//! * Desktop: a background task sleeps until the next reminder is due (or the
//!   notes change) and shows it as a system notification with
//!   tauri-plugin-notification. That works while Notter runs, and it keeps
//!   running in the tray by default. Reminders that went off while it wasn't
//!   running, or came by sync after their time, are shown once later (if at
//!   most a day old, see notter_core::reminders::Planner). What was shown is
//!   remembered in `<app data>/reminders.json` (never synced: each device
//!   notifies on its own). Clicking a notification opens its note; its
//!   buttons snooze it (10 min, 1 hour, tomorrow at 09:00), kept in the same
//!   log until it pops up again.
//! * Android: the phone shows them itself, also when Notter is closed or the
//!   phone sleeps. The reminders coming up are handed to NotterPlugin.kt
//!   (gen/android/.../Reminders.kt), which keeps them and sets exact alarms;
//!   they're handed over again after start, edits and sync (also the
//!   background sync). Ones the phone only got after their time (sync) are
//!   handed over once with that time, and it shows them right away as missed.
//!   What was handed over is remembered in the same `reminders.json`. Tapping
//!   a notification opens its note (`take_reminder_tap`); Reminders.kt snoozes
//!   them itself.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{Local, NaiveDateTime};
use notter_core::reminders::{NotifyLog, Planner, Reminder, Snoozed};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::settings::Settings;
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
    /// Desktop: notifications just snoozed, for the next pass to keep.
    #[cfg_attr(mobile, allow(dead_code))]
    snoozed: Mutex<Vec<Snoozed>>,
}

/// Which notifications the settings ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub reminders: bool,
    /// Countdowns reaching zero (only with `reminders`).
    pub countdowns: bool,
}

impl Wanted {
    pub fn of(settings: &Settings) -> Self {
        Self {
            reminders: settings.reminder_notifications,
            countdowns: settings.reminder_notifications && settings.countdown_notifications,
        }
    }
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

/// Reminders (and countdowns, with `countdowns`) not ticked off that go off
/// from `from` to `to`, and the time of the next one after `to`. Empty
/// without a notes folder.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn due_and_next(
    state: &AppState,
    from: NaiveDateTime,
    to: NaiveDateTime,
    countdowns: bool,
) -> (Vec<Reminder>, Option<NaiveDateTime>) {
    let Ok(lib) = state.library() else {
        return (Vec::new(), None);
    };
    let Ok(l) = lib.lock() else {
        return (Vec::new(), None);
    };
    due_in(&l, from, to, countdowns)
}

/// [`due_and_next`] for a library at hand.
fn due_in(
    l: &notter_core::Library,
    from: NaiveDateTime,
    to: NaiveDateTime,
    countdowns: bool,
) -> (Vec<Reminder>, Option<NaiveDateTime>) {
    let due = l.reminders_due(from, to, countdowns).unwrap_or_else(|e| {
        log::warn!("couldn't read reminders: {e}");
        Vec::new()
    });
    let next = l.next_reminder_after(to, countdowns).ok().flatten();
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
/// the reminders coming up (each time of a repeating one, for a while), and
/// once each, those it got only after they went off (sync), with their time
/// in the past, which it shows right away. None when reminder notifications
/// are off. Also used by the background sync (background_sync.rs), without
/// the app: `data_dir` keeps what was handed over.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn alarms_in(wanted: Wanted, lib: &notter_core::Library, data_dir: &Path) -> Vec<Alarm> {
    // The app and the background sync may ask at once (same process).
    static HANDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = HANDING.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_local();
    let mut planner = Planner::new(load_log(data_dir), now);
    let alarms = plan_alarms(wanted, lib, &mut planner, now);
    save_log(data_dir, planner.log());
    alarms
}

/// [`alarms_in`] with the log at hand.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn plan_alarms(
    wanted: Wanted,
    lib: &notter_core::Library,
    planner: &mut Planner,
    now: NaiveDateTime,
) -> Vec<Alarm> {
    if !wanted.reminders {
        planner.skip(now);
        return Vec::new();
    }
    let (went_off, _) = due_in(lib, planner.window_start(now), now, wanted.countdowns);
    let late = planner.take(&went_off, now);
    let far = now + chrono::Duration::days(366 * 100);
    let (coming, _) = due_in(lib, now, far, wanted.countdowns);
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

/// Android's countdown and Today widgets (Widgets.kt): the reminders and
/// countdowns coming up, as JSON text `{ countdowns: [...], reminders:
/// [...] }`, each `{ note, title, text, at, timed }` (`at`: milliseconds since
/// 1970; a countdown's end, which for one without a time is the start of its
/// day). Countdowns ending today are kept (the widget says "Today").
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn agenda_json(lib: &notter_core::Library) -> String {
    agenda_at(lib, now_local()).to_string()
}

fn agenda_at(lib: &notter_core::Library, now: NaiveDateTime) -> serde_json::Value {
    const MAX_COUNTDOWNS: usize = 30;
    const MAX_REMINDERS: usize = 12;
    let today = now.date().and_hms_opt(0, 0, 0).unwrap_or(now);
    let due = lib
        .reminders_due(today, now + chrono::Duration::days(400), true)
        .unwrap_or_default();
    let mut countdowns = Vec::new();
    let mut reminders = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in due {
        let Some(at) = r.due_at() else { continue };
        let entry = |when: NaiveDateTime| {
            serde_json::json!({
                "note": r.id,
                "title": r.title,
                "text": r.text,
                "at": epoch_ms(when),
                "timed": r.timed,
            })
        };
        if r.countdown {
            let end = if r.timed {
                at
            } else {
                at.date().and_hms_opt(0, 0, 0).unwrap_or(at)
            };
            if countdowns.len() < MAX_COUNTDOWNS && end >= today {
                countdowns.push(entry(end));
            }
        } else if at >= now && reminders.len() < MAX_REMINDERS {
            // A repeating one once, at its next time.
            let key = (r.id.clone(), r.text.clone());
            if r.repeat.is_empty() || seen.insert(key) {
                reminders.push(entry(at));
            }
        }
    }
    serde_json::json!({ "countdowns": countdowns, "reminders": reminders })
}

// ---- desktop: show them while Notter runs ---------------------------------------

#[cfg(desktop)]
mod desktop {
    use std::time::Instant;

    use tauri::{AppHandle, Emitter, Manager};
    use tauri_plugin_notification::{Action, ActionType, NotificationExt};

    use super::*;

    /// Save the log at least this often while nothing is shown (it says up
    /// to when reminders were looked at).
    const SAVE_EVERY: Duration = Duration::from_secs(10 * 60);

    /// The notifications' buttons (notter_core::reminders::SNOOZE_CHOICES).
    const ACTION_TYPE: &str = "reminder";

    pub fn setup(app: &AppHandle) {
        #[cfg(windows)]
        register_app_id(app);
        let buttons = notter_core::reminders::SNOOZE_CHOICES
            .iter()
            .map(|(id, label)| Action::builder(*id, *label).build())
            .collect();
        if let Err(e) = app.notification().register_action_types(vec![
            ActionType::builder(ACTION_TYPE).actions(buttons).build(),
        ]) {
            log::warn!("couldn't add the snooze buttons: {e}");
        }
        // A click on a notification opens Notter at its note, one on a button
        // snoozes it (while the notification is on screen; Windows doesn't
        // report clicks in its notification centre to an app that isn't
        // packaged).
        let handle = app.clone();
        let _ = app.notification().on_action(move |performed| {
            let extra = |key: &str| {
                performed
                    .notification()
                    .and_then(|n| n.extra().get(key).and_then(|v| v.as_str()))
                    .map(str::to_string)
            };
            if performed.action_id() == "tap" {
                crate::background::show_main(&handle);
                if let Some(id) = extra("noteId") {
                    let _ = handle.emit(OPEN_NOTE_EVENT, id);
                }
                return;
            }
            let until = notter_core::reminders::snooze_until(performed.action_id(), now_local());
            if let (Some(until), Some(note), Some(title), Some(body)) =
                (until, extra("noteId"), extra("title"), extra("body"))
            {
                let mgr = &handle.state::<AppState>().reminders;
                if let Ok(mut list) = mgr.snoozed.lock() {
                    list.push(Snoozed {
                        note,
                        title,
                        body,
                        at: until.format(notter_core::reminders::DUE_FORMAT).to_string(),
                    });
                }
                mgr.kick();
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
        let wanted = Wanted::of(&state.settings());
        let (due, next) = due_and_next(&state, planner.window_start(now), now, wanted.countdowns);
        let just_snoozed = std::mem::take(
            &mut *state
                .reminders
                .snoozed
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        let changed = !just_snoozed.is_empty();
        for s in just_snoozed {
            planner.snooze(s);
        }
        let alerts = if wanted.reminders {
            planner.take(&due, now)
        } else {
            planner.skip(now);
            Vec::new()
        };
        // Turned off meanwhile: snoozed ones don't come back either.
        let again = if wanted.reminders {
            planner.take_snoozed(now)
        } else {
            planner.clear_snoozed();
            Vec::new()
        };
        for a in &alerts {
            let (title, body) = notification_text(&a.title, &a.texts, a.due, a.missed);
            show(app, notification_id(&a.key()), &title, &body, &a.note);
        }
        for s in &again {
            let id = notification_id(&format!("{}|{}|snoozed", s.note, s.body));
            show(app, id, &s.title, &s.body, &s.note);
        }
        if changed || !alerts.is_empty() || !again.is_empty() || saved.elapsed() >= SAVE_EVERY {
            save_log(data_dir, planner.log());
            *saved = Instant::now();
        }
        next.into_iter().chain(planner.next_snoozed()).min()
    }

    /// Shows a notification with the snooze buttons; they and a click get
    /// what they need from its extras.
    fn show(app: &AppHandle, id: i32, title: &str, body: &str, note: &str) {
        // Some Linux notification services (KDE, Xfce) read the text as markup
        // and make links clickable: a note's text is shown as written.
        #[cfg(target_os = "linux")]
        let shown_body = super::plain_markup(body);
        #[cfg(not(target_os = "linux"))]
        let shown_body = body.to_string();
        let shown = app
            .notification()
            .builder()
            .id(id)
            .title(title)
            .body(shown_body)
            .action_type_id(ACTION_TYPE)
            .extra("noteId", note)
            .extra("title", title)
            .extra("body", body)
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
        let wanted = Wanted::of(&state.settings());
        let Ok(lib) = state.library() else {
            return Vec::new();
        };
        let Ok(l) = lib.lock() else {
            return Vec::new();
        };
        alarms_in(wanted, &l, &state.data_dir)
    }

    pub async fn run(app: AppHandle, mgr: std::sync::Arc<Reminders>) {
        listen_for_taps(&app).await;
        let mut last: Option<Vec<Alarm>> = None;
        loop {
            let next = alarms(&app);
            let enabled = Wanted::of(&app.state::<AppState>().settings()).reminders;
            send_agenda(&app).await;
            if last.as_ref() != Some(&next) {
                // Turned off: the phone forgets snoozed ones too.
                let args = serde_json::json!({ "alarms": next, "enabled": enabled });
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

    /// The countdown and Today widgets get what's coming up.
    async fn send_agenda(app: &AppHandle) {
        let agenda = {
            let state = app.state::<AppState>();
            let Ok(lib) = state.library() else { return };
            let Ok(l) = lib.lock() else { return };
            agenda_json(&l)
        };
        let args = serde_json::json!({ "data": agenda });
        if let Err(e) = handle(app)
            .run_mobile_plugin_async::<serde_json::Value>("updateAgenda", args)
            .await
        {
            log::warn!("couldn't update the widgets' reminders: {e}");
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
    l.reminders(now_local()).map_err(|e| e.to_string())
}

/// The Calendar: reminders and countdowns not ticked off from `from` to `to`
/// (local times, "2026-12-01 00:00", at most about a year apart), a
/// repeating one at each of its times, soonest first.
#[tauri::command]
pub async fn calendar_reminders(
    state: tauri::State<'_, AppState>,
    from: String,
    to: String,
) -> Result<Vec<Reminder>, String> {
    let parse = |s: &str| {
        notter_core::reminders::parse_due(s).ok_or_else(|| format!("Not a date and time: {s}"))
    };
    let (from, to) = (parse(&from)?, parse(&to)?);
    if to < from || to - from > chrono::Duration::days(400) {
        return Err("The calendar shows at most a year at a time.".into());
    }
    let lib = state.library()?;
    let l = lib.lock().map_err(|e| e.to_string())?;
    l.reminders_due(from, to, true).map_err(|e| e.to_string())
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

    const ALL: Wanted = Wanted {
        reminders: true,
        countdowns: true,
    };
    const OFF: Wanted = Wanted {
        reminders: false,
        countdowns: false,
    };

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
        let alarms = plan_alarms(ALL, &lib, &mut planner, now);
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
        let again = plan_alarms(ALL, &lib, &mut planner, at("2026-12-01 14:31"));
        assert_eq!(
            again.iter().map(|a| a.note.as_str()).collect::<Vec<_>>(),
            ["soon"]
        );
        // 18:00 came and the phone's alarm showed it: not again as missed.
        assert!(plan_alarms(ALL, &lib, &mut planner, at("2026-12-01 18:05")).is_empty());
        // Notifications off: nothing, and nothing from meanwhile later.
        assert!(plan_alarms(OFF, &lib, &mut planner, at("2026-12-01 18:06")).is_empty());
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_phone_gets_each_time_of_repeating_reminders_and_countdowns() {
        let (dir, lib) = library(
            "repeat",
            &[
                (
                    "daily",
                    "2026-11-01 10:00:00",
                    "# Habits\nStretch ⏰ 2026-11-01 08:00 🔁 every day\n- [ ] Rent ⏰ 2026-12-05 10:00 🔁 every month",
                ),
                (
                    "launch",
                    "2026-11-01 10:00:00",
                    "# Launch\nGo live ⏳ 2026-12-02 18:00",
                ),
            ],
        );
        let now = at("2026-12-01 12:00");
        let mut planner = Planner::new(NotifyLog::default(), now);
        let alarms = plan_alarms(ALL, &lib, &mut planner, now);
        let got: Vec<(String, &str)> = alarms
            .iter()
            .take(4)
            .map(|a| {
                let t = chrono::DateTime::from_timestamp_millis(a.at).unwrap();
                let local = t.with_timezone(&Local).naive_local();
                (local.format("%d %H:%M").to_string(), a.body.as_str())
            })
            .collect();
        assert_eq!(
            got,
            [
                ("02 08:00".to_string(), "Stretch"),
                ("02 18:00".to_string(), "⏳ Go live: countdown finished"),
                ("03 08:00".to_string(), "Stretch"),
                ("04 08:00".to_string(), "Stretch"),
            ]
        );
        // The to-do once, at its time; the daily one for a while (100 times).
        assert_eq!(alarms.iter().filter(|a| a.body == "Rent").count(), 1);
        assert_eq!(alarms.iter().filter(|a| a.body == "Stretch").count(), 100);
        // Countdown notifications off: no countdown.
        let mut planner = Planner::new(NotifyLog::default(), now);
        let some = Wanted {
            reminders: true,
            countdowns: false,
        };
        let alarms = plan_alarms(some, &lib, &mut planner, now);
        assert!(alarms.iter().all(|a| !a.body.starts_with('⏳')));
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_widgets_get_whats_coming_up() {
        let (dir, lib) = library(
            "agenda",
            &[(
                "a",
                "2026-11-01 10:00:00",
                "# Plans\nLaunch ⏳ 2026-12-02 18:00\nNew year ⏳ 2027-01-01\nToday's party ⏳ 2026-12-01\nOld ⏳ 2026-11-01\nCall ⏰ 2026-12-01 15:00\nEarlier ⏰ 2026-12-01 09:00\nStretch ⏰ 2026-11-01 08:00 🔁 every day",
            )],
        );
        let a = agenda_at(&lib, at("2026-12-01 12:00"));
        let texts = |key: &str| -> Vec<String> {
            a[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["text"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(texts("countdowns"), ["Today's party", "Launch", "New year"]);
        // A repeating one once, at its next time.
        assert_eq!(texts("reminders"), ["Call", "Stretch"]);
        // A countdown without a time ends at the start of its day.
        assert_eq!(
            a["countdowns"][2]["at"].as_i64(),
            epoch_ms(at("2027-01-01 00:00"))
        );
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
