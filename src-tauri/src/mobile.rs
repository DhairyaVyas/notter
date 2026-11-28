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
