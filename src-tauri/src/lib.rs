mod addons;
mod autobackup;
mod background;
mod background_sync;
mod biometric;
mod capture;
mod commands;
mod history;
mod links;
mod lock;
mod mobile;
mod notes_place;
mod notewindows;
mod reminders;
mod secrets;
mod settings;
mod smart;
mod state;
mod sync;
mod webaddons;
mod widgets;
// Which windows may call which commands (used by build.rs; checked by its tests).
#[cfg(test)]
mod window_commands;

use std::time::Duration;

use tauri::Manager;

use crate::state::AppState;

/// When the process started (for measuring start-up time).
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// What is remembered about the main window: everything but whether it's
/// visible (we decide when it becomes visible, after the UI drew).
#[cfg(desktop)]
const WINDOW_STATE: tauri_plugin_window_state::StateFlags =
    tauri_plugin_window_state::StateFlags::all()
        .difference(tauri_plugin_window_state::StateFlags::VISIBLE);

/// Keeps every window on the app's own pages, so nothing in a note (or an old
/// version of one) can send a window to a website, such as a fake Notter page
/// asking for a password. Links open in the browser instead (`openExternal`).
fn nav_guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("notter-nav-guard")
        .on_navigation(|_, url| {
            let ok = app_page(url);
            if !ok {
                log::warn!(
                    "Kept a window from leaving the app ({} address)",
                    url.scheme()
                );
            }
            ok
        })
        .build()
}

/// The app's own pages: `tauri://localhost` (macOS, Linux) or `http(s)://tauri.localhost`
/// (Windows, Android), and the dev server while developing.
fn app_page(url: &tauri::Url) -> bool {
    match url.scheme() {
        "tauri" => true,
        "http" | "https" => url.host_str() == Some("tauri.localhost") || cfg!(dev),
        "about" => url.path() == "blank",
        _ => false,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    STARTED.get_or_init(std::time::Instant::now);
    let mut builder = tauri::Builder::default();
    // First of all: a second copy of the app hands over to the running one and quits.
    #[cfg(desktop)]
    {
        builder = builder.plugin(background::single_instance());
    }
    builder = builder
        .plugin(nav_guard())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(mobile::init())
        // Formulas / Diagrams add-ons: their checked scripts for the web view.
        .register_asynchronous_uri_scheme_protocol(webaddons::SCHEME, webaddons::protocol);

    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_process::init())
            // Reminders (desktop): system notifications.
            .plugin(tauri_plugin_notification::init())
            .plugin(
                tauri_plugin_window_state::Builder::default()
                    .with_state_flags(WINDOW_STATE)
                    // The Quick Note window places itself; note windows open
                    // next to the window they came from.
                    .with_denylist(&[capture::LABEL])
                    .with_filter(|label| !label.starts_with(notewindows::PREFIX))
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
            let folder = notes_place::startup_folder(app.handle(), &state);
            app.manage(state);
            if let Some(folder) = folder {
                let state = app.state::<AppState>();
                if let Err(e) = state.open_library(app.handle(), &folder) {
                    log::error!("couldn't open notes folder {}: {e}", folder.display());
                }
            }

            // The tray icon, and starting hidden at sign-in (before Quick Note,
            // which waits for the main window unless it stays hidden).
            #[cfg(desktop)]
            background::setup(app.handle());
            // Quick Note: the system-wide shortcut and its window.
            #[cfg(desktop)]
            capture::setup(app.handle());

            commands::spawn_update_check(app.handle().clone());
            sync::start(app.handle().clone());
            // Android's background sync job leaves syncing to the app from now on.
            background_sync::app_started(app.handle());
            smart::start(app.handle().clone());
            lock::start(app.handle().clone());
            reminders::start(app.handle().clone());
            autobackup::start(app.handle().clone());

            // The window starts hidden and is shown once the UI has drawn
            // (unless Notter started at sign-in: then it waits in the tray).
            // Its title always comes from `productName`, so the app name lives
            // in exactly one place (src-tauri/tauri.conf.json).
            #[cfg(desktop)]
            if let Some(window) = app.get_webview_window("main") {
                window.set_title(&app.package_info().name)?;
                // Safety net: show the window even if the UI never says it's ready.
                let w = window.clone();
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(2500));
                    if !w.is_visible().unwrap_or(true) && !background::starts_hidden(&handle) {
                        let _ = w.show();
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::frontend_ready,
            commands::pick_notes_folder,
            commands::set_notes_folder,
            commands::open_settings,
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
            webaddons::addons_status,
            webaddons::addon_install,
            webaddons::addon_remove,
            webaddons::addon_css,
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
            commands::set_folder_color,
            commands::set_folder_hidden,
            commands::move_folder,
            commands::delete_folder,
            commands::search,
            commands::save_attachment,
            commands::show_notes_folder,
            commands::export_zip,
            commands::import_folder,
            commands::check_for_update,
            commands::math_eval,
            commands::link_title,
            commands::export_zip_share,
            commands::import_folder_android,
            commands::sync_status,
            commands::sync_now,
            commands::sync_flush,
            commands::sync_secrets_saved,
            commands::sync_test,
            commands::sync_configure,
            sync::sync_answer,
            lock::lock_status,
            lock::set_lock_password,
            lock::unlock_session,
            lock::lock_session,
            lock::lock_note,
            lock::read_locked_note,
            lock::save_locked_note,
            lock::remove_note_lock,
            lock::change_lock_password,
            lock::unlocked_file_copy,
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
            background::background_status,
            background::close_main_window,
            notewindows::open_note_window,
            reminders::list_reminders,
            reminders::calendar_reminders,
            commands::list_todos,
            autobackup::backup_status,
            autobackup::backup_choose_folder,
            autobackup::backup_now,
            biometric::biometric_status,
            biometric::biometric_enable,
            biometric::biometric_unlock,
            biometric::biometric_disable,
            commands::tick_todo,
            reminders::reminder_permission,
            background_sync::background_sync_status,
            background_sync::allow_background_sync,
            reminders::open_notification_settings,
            mobile::move_to_background,
            reminders::take_reminder_tap,
            widgets::widgets_update,
            widgets::widget_sources,
            widgets::take_widget_action,
            mobile::system_insets,
            mobile::set_secure_screen,
            mobile::set_system_bars_dark,
            notes_place::notes_place,
            notes_place::notes_place_access,
            notes_place::notes_place_move,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting the app")
        .run(|app, event| {
            // Mac: clicking the Dock icon brings back the window closed into the menu bar.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                background::show_main(app);
            }
            let _ = (app, event);
        });
}
