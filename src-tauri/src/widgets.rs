//! Android home-screen widgets (gen/android/.../Widgets.kt): a notes list
//! (pinned, recent or one folder) and quick buttons (new note, today's note,
//! last note, search).
//!
//! The UI (src/lib/widgets.svelte.ts) hands the widgets what the lists show
//! whenever the notes change, and takes the action of a tapped widget. These
//! commands do nothing on other systems.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// A widget was tapped while Notter runs (call `take_widget_action`).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const WIDGET_TAP_EVENT: &str = "widget-tapped";
/// A notes list widget now shows another folder: send the widgets their notes again.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const WIDGETS_CHANGED_EVENT: &str = "widgets-changed";

/// Which notes the widgets need.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetSources {
    /// A notes list widget is on the home screen.
    pub lists: bool,
    /// Folders shown by notes list widgets.
    pub folders: Vec<String>,
}

/// What a tapped widget asked for: `new`, `today`, `last`, `search` or `open` (with `note`).
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetAction {
    pub what: Option<String>,
    pub note: Option<String>,
    pub folder: Option<String>,
}

/// Hands the widgets what their lists show (JSON, see Widgets.kt).
#[tauri::command]
pub async fn widgets_update(app: AppHandle, data: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return android::handle(&app)
        .run_mobile_plugin_async::<serde_json::Value>(
            "updateWidgets",
            serde_json::json!({ "data": data }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string());
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, data);
        Ok(())
    }
}

/// Which notes the widgets on the home screen need (none on other systems).
#[tauri::command]
pub async fn widget_sources(app: AppHandle) -> Result<WidgetSources, String> {
    #[cfg(target_os = "android")]
    {
        android::listen(&app).await;
        return android::handle(&app)
            .run_mobile_plugin_async("widgetSources", ())
            .await
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(WidgetSources::default())
    }
}

/// The widget tap since the last call, if any.
#[tauri::command]
pub async fn take_widget_action(app: AppHandle) -> Result<Option<WidgetAction>, String> {
    #[cfg(target_os = "android")]
    {
        android::listen(&app).await;
        let a: WidgetAction = android::handle(&app)
            .run_mobile_plugin_async("takeWidgetAction", ())
            .await
            .map_err(|e| e.to_string())?;
        return Ok(a.what.is_some().then_some(a));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, Emitter, Manager};

    use super::{WIDGET_TAP_EVENT, WIDGETS_CHANGED_EVENT};

    pub fn handle(app: &AppHandle) -> tauri::plugin::PluginHandle<tauri::Wry> {
        app.state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone()
    }

    /// Asks NotterPlugin (once) to say when a widget is tapped, or a notes
    /// list widget is set to another folder, while Notter runs.
    pub async fn listen(app: &AppHandle) {
        static LISTENING: AtomicBool = AtomicBool::new(false);
        if LISTENING.swap(true, Ordering::SeqCst) {
            return;
        }
        for (event, ui_event) in [
            ("widget", WIDGET_TAP_EVENT),
            ("widgets", WIDGETS_CHANGED_EVENT),
        ] {
            let emitter = app.clone();
            let channel = tauri::ipc::Channel::<serde_json::Value>::new(move |_| {
                let _ = emitter.emit(ui_event, ());
                Ok(())
            });
            let args = serde_json::json!({ "event": event, "handler": channel });
            if let Err(e) = handle(app)
                .run_mobile_plugin_async::<serde_json::Value>("registerListener", args)
                .await
            {
                log::warn!("can't listen for widget taps: {e}");
                LISTENING.store(false, Ordering::SeqCst);
            }
        }
    }
}
