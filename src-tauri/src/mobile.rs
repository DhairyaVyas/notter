//! Android-only extras, implemented in Kotlin (gen/android/.../NotterPlugin.kt):
//! the share sheet for exports, picking a folder to import, room for the
//! system bars and the keyboard (SystemBars.kt), and keeping locked notes
//! private (Privacy.kt): no screenshots or recent-apps preview while one is
//! open, and locking them after a minute in the background. Also Android's
//! print dialog (Printing.kt).
//!
//! The commands here do nothing on other systems.

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};

/// Android: the system bars or the keyboard changed; payload: [`SystemInsets`].
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const INSETS_EVENT: &str = "system-insets";

/// Room the page leaves for the status bar, the navigation bar and the camera
/// cut-out, in CSS pixels (the CSS variables `--notter-inset-*`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// More than any real bar or cut-out (CSS pixels).
const MAX_INSET: f64 = 400.0;

impl SystemInsets {
    /// What Android reported, as `{ top, right, bottom, left }`; `{}` (not
    /// known yet) or anything else gives None. Kept to sane sizes.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn from_plugin(v: serde_json::Value) -> Option<Self> {
        if !v.as_object()?.contains_key("top") {
            return None;
        }
        let i: Self = serde_json::from_value(v).ok()?;
        let fit = |x: f64| {
            if x.is_finite() {
                x.clamp(0.0, MAX_INSET)
            } else {
                0.0
            }
        };
        Some(Self {
            top: fit(i.top),
            right: fit(i.right),
            bottom: fit(i.bottom),
            left: fit(i.left),
        })
    }
}

#[cfg(target_os = "android")]
pub struct NotterMobile<R: Runtime>(pub tauri::plugin::PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("notter-mobile")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let handle =
                    _api.register_android_plugin("io.github.dhairyavyas.notter", "NotterPlugin")?;
                _app.manage(NotterMobile(handle));
            }
            Ok(())
        })
        .build()
}

/// Android: the room to leave for the system bars (None elsewhere, or before
/// Android has said). Changes come as [`INSETS_EVENT`].
#[tauri::command]
pub async fn system_insets(app: AppHandle) -> Result<Option<SystemInsets>, String> {
    #[cfg(target_os = "android")]
    {
        android::listen(&app).await;
        let v: serde_json::Value = android::handle(&app)
            .run_mobile_plugin_async("systemInsets", ())
            .await
            .map_err(|e| e.to_string())?;
        return Ok(SystemInsets::from_plugin(v));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

/// Android: `secure` while a locked note is open and readable: no screenshots,
/// screen recordings or recent-apps preview of it.
#[tauri::command]
pub async fn set_secure_screen(app: AppHandle, secure: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android::listen(&app).await;
        return android::handle(&app)
            .run_mobile_plugin_async::<serde_json::Value>(
                "setSecure",
                serde_json::json!({ "secure": secure }),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, secure);
        Ok(())
    }
}

/// Android: the app's theme is `dark` (its own setting, or the phone's), so
/// the status and navigation bar icons are drawn light, else dark.
#[tauri::command]
pub async fn set_system_bars_dark(app: AppHandle, dark: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return android::handle(&app)
            .run_mobile_plugin_async::<serde_json::Value>(
                "setSystemBarsDark",
                serde_json::json!({ "dark": dark }),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, dark);
        Ok(())
    }
}

/// Android: the system print dialog (printers, and "Save as PDF") for the
/// page as it shows now; `job` names the print job. Returns once Android is
/// done with the page: it lays the page out and writes it after the dialog
/// opened, and again whenever the paper or the printer changes.
#[cfg(target_os = "android")]
pub async fn print(app: &AppHandle, job: &str) -> Result<(), String> {
    android::handle(app)
        .run_mobile_plugin_async::<serde_json::Value>(
            "printPage",
            serde_json::json!({ "title": job }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, Emitter, Manager};

    use super::{INSETS_EVENT, SystemInsets};

    pub fn handle(app: &AppHandle) -> tauri::plugin::PluginHandle<tauri::Wry> {
        app.state::<super::NotterMobile<tauri::Wry>>().0.clone()
    }

    /// Locks the locked notes (Notter was in the background for a minute).
    async fn background_lock(app: AppHandle) {
        let unlocked = crate::lock::lock_status(app.clone())
            .await
            .map(|s| s.unlocked)
            .unwrap_or(true);
        if unlocked && let Err(e) = crate::lock::lock_session(app).await {
            log::warn!("couldn't lock the locked notes in the background: {e}");
        }
    }

    /// Asks NotterPlugin (once) to say when the system bars change and when
    /// Notter has been in the background for a minute.
    pub async fn listen(app: &AppHandle) {
        static LISTENING: AtomicBool = AtomicBool::new(false);
        if LISTENING.swap(true, Ordering::SeqCst) {
            return;
        }
        let emitter = app.clone();
        let insets = tauri::ipc::Channel::<serde_json::Value>::new(move |body| {
            if let Some(i) = body
                .deserialize::<serde_json::Value>()
                .ok()
                .and_then(SystemInsets::from_plugin)
            {
                let _ = emitter.emit(INSETS_EVENT, i);
            }
            Ok(())
        });
        let locker = app.clone();
        let lock = tauri::ipc::Channel::<serde_json::Value>::new(move |_| {
            tauri::async_runtime::spawn(background_lock(locker.clone()));
            Ok(())
        });
        for (event, channel) in [("insets", insets), ("backgroundLock", lock)] {
            let args = serde_json::json!({ "event": event, "handler": channel });
            if let Err(e) = handle(app)
                .run_mobile_plugin_async::<serde_json::Value>("registerListener", args)
                .await
            {
                log::warn!("can't listen for {event}: {e}");
                LISTENING.store(false, Ordering::SeqCst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn insets_from_the_plugin() {
        let i = SystemInsets::from_plugin(
            json!({ "top": 24.0, "right": 0, "bottom": 48.5, "left": 0 }),
        );
        assert_eq!(
            i,
            Some(SystemInsets {
                top: 24.0,
                right: 0.0,
                bottom: 48.5,
                left: 0.0
            })
        );
    }

    #[test]
    fn no_insets_until_android_says() {
        assert_eq!(SystemInsets::from_plugin(json!({})), None);
        assert_eq!(SystemInsets::from_plugin(json!(null)), None);
        assert_eq!(SystemInsets::from_plugin(json!("24px")), None);
        assert_eq!(SystemInsets::from_plugin(json!({ "top": "24px" })), None);
    }

    #[test]
    fn insets_are_kept_to_sane_sizes() {
        let i = SystemInsets::from_plugin(json!({ "top": -5, "bottom": 1e9 })).unwrap();
        assert_eq!(i.top, 0.0);
        assert_eq!(i.bottom, MAX_INSET);
        assert_eq!(i.left, 0.0);
    }

    #[test]
    fn the_page_gets_these_names() {
        // src/lib/systemBars.ts reads exactly these.
        let v = serde_json::to_value(SystemInsets {
            top: 1.0,
            right: 2.0,
            bottom: 3.0,
            left: 4.0,
        })
        .unwrap();
        assert_eq!(
            v,
            json!({ "top": 1.0, "right": 2.0, "bottom": 3.0, "left": 4.0 })
        );
    }
}

/// Android: Back on the top screen puts Notter in the background (it keeps
/// running and comes back where it was), like other apps. Nothing elsewhere.
#[tauri::command]
pub async fn move_to_background(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        return android::handle(&app)
            .run_mobile_plugin_async::<serde_json::Value>("moveToBack", ())
            .await
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}
