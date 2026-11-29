mod addons;
mod capture;
mod commands;
mod history;
mod links;
mod lock;
mod mobile;
mod secrets;
mod settings;
mod smart;
mod state;
mod sync;

use std::path::PathBuf;
use std::time::Duration;

use tauri::Manager;

use crate::state::AppState;

/// When the process started (for measuring start-up time).
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    STARTED.get_or_init(std::time::Instant::now);
    #[allow(unused_mut)] // only reassigned on desktop
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(mobile::init());

    #[cfg(desktop)]
    {
        use tauri_plugin_window_state::StateFlags;
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_process::init())
            .plugin(
                tauri_plugin_window_state::Builder::default()
                    // We decide when the window becomes visible (after the UI drew).
                    .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                    // The Quick Note window places itself.
                    .with_denylist(&[capture::LABEL])
                    .build(),
            );
    }

    builder
        .setup(|app| {
            // A small log file in the app's log folder helps when something goes wrong.
            app.handle().plugin(
                tauri_plugin_log::Builder::default()
                    .level(log::LevelFilter::Info)
                    .max_file_size(1_000_000)
                    .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                    .build(),
            )?;

            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let state = AppState::new(data_dir);

            // Open the notes folder right away so the first screen has notes.
            let folder = if cfg!(mobile) {
                Some(commands::default_notes_folder(app.handle()))
            } else {
                state.settings().notes_folder.map(PathBuf::from)
            };
            app.manage(state);
            if let Some(folder) = folder {
                let state = app.state::<AppState>();
                if let Err(e) = state.open_library(app.handle(), &folder) {
                    log::error!("couldn't open notes folder {}: {e}", folder.display());
                }
            }

            // Quick Note: the system-wide shortcut and its window.
            #[cfg(desktop)]
            capture::setup(app.handle());

            commands::spawn_update_check(app.handle().clone());
            sync::start(app.handle().clone());
            smart::start(app.handle().clone());
            lock::start(app.handle().clone());

            // The window starts hidden and is shown once the UI has drawn.
            // Its title always comes from `productName`, so the app name lives
            // in exactly one place (src-tauri/tauri.conf.json).
            #[cfg(desktop)]
            if let Some(window) = app.get_webview_window("main") {
                window.set_title(&app.package_info().name)?;
                // Safety net: show the window even if the UI never says it's ready.
                let w = window.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(2500));
                    if !w.is_visible().unwrap_or(true) {
                        let _ = w.show();
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::frontend_ready,
            commands::set_notes_folder,
            commands::update_settings,
            commands::list_notes,
            commands::read_note,
            commands::save_note,
            commands::create_note,
            commands::duplicate_note,
            commands::export_note,
            commands::print_page,
            commands::open_attachment,
            commands::read_attachment,
            commands::ai_status,
            smart::smart_status,
            smart::smart_install,
            smart::smart_remove,
            smart::smart_search,
            commands::ai_install,
            commands::ai_remove,
            commands::ai_connect_claude_desktop,
            commands::scan_progress,
            commands::set_pinned,
            commands::set_note_math,
            commands::move_note,
            commands::trash_note,
            commands::restore_note,
            commands::purge_note,
            commands::empty_trash,
            commands::create_folder,
            commands::rename_folder,
            commands::move_folder,
            commands::delete_folder,
            commands::search,
            commands::save_attachment,
            commands::show_notes_folder,
            commands::export_zip,
            commands::import_folder,
            commands::check_for_update,
            commands::math_eval,
            commands::export_zip_share,
            commands::import_folder_android,
            commands::sync_status,
            commands::sync_now,
            commands::sync_flush,
            commands::sync_secrets_saved,
            commands::sync_test,
            commands::sync_configure,
            lock::lock_status,
            lock::set_lock_password,
            lock::unlock_session,
            lock::lock_session,
            lock::lock_note,
            lock::read_locked_note,
            lock::save_locked_note,
            lock::remove_note_lock,
            lock::change_lock_password,
            history::list_versions,
            history::read_version,
            history::read_locked_version,
            history::restore_version,
            history::deleted_notes_with_history,
            links::list_tags,
            links::notes_with_tag,
            links::backlinks,
            links::outgoing_links,
            links::resolve_link,
            links::rename_links,
            capture::capture_init,
            capture::capture_status,
            capture::capture_reregister,
            capture::capture_open,
            capture::capture_ready,
            capture::capture_close,
            capture::take_share,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the app");
}
