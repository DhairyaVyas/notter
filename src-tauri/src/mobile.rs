//! Android-only extras, implemented in Kotlin (gen/android/.../NotterPlugin.kt):
//! the share sheet for exports, and picking a folder to import.

use tauri::Runtime;
use tauri::plugin::{Builder, TauriPlugin};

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

/// Android: Back on the top screen puts Notter in the background (it keeps
/// running and comes back where it was), like other apps. Nothing elsewhere.
#[tauri::command]
pub async fn move_to_background(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        app.state::<NotterMobile<tauri::Wry>>()
            .0
            .run_mobile_plugin_async::<serde_json::Value>("moveToBack", ())
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}
