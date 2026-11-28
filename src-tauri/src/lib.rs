use serde::Serialize;
use tauri::Manager;

/// Basic facts about the running app, shown in the UI.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    /// The app's display name (the `productName` in tauri.conf.json).
    name: String,
    version: String,
    core_version: &'static str,
    platform: &'static str,
}

#[tauri::command]
fn app_info(app: tauri::AppHandle) -> AppInfo {
    let pkg = app.package_info();
    AppInfo {
        name: pkg.name.clone(),
        version: pkg.version.to_string(),
        core_version: notter_core::VERSION,
        platform: std::env::consts::OS,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            // The window starts hidden so it never flashes with a placeholder
            // title. Its title always comes from `productName`, so the app name
            // lives in exactly one place (src-tauri/tauri.conf.json).
            #[cfg(desktop)]
            if let Some(window) = app.get_webview_window("main") {
                window.set_title(&app.package_info().name)?;
                window.show()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![app_info])
        .run(tauri::generate_context!())
        .expect("error while running the app");
}
