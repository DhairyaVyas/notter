//! Keeping Notter running in the background (desktop).
//!
//! * With `keepRunning` on (the default) an icon sits in the system tray (the
//!   menu bar on a Mac) and closing the main window only hides it, so the
//!   Quick Note shortcut keeps working. "Quit Notter" in the icon's menu really
//!   quits. Without the icon (setting off, or a computer without a tray)
//!   closing the window quits, as before.
//! * `openAtLogin` asks the system to start Notter at sign-in with
//!   `--background`: then only the tray icon appears, not the window.
//! * Only one copy runs at a time: starting Notter again (Start menu, Dock, …)
//!   shows the window of the copy that's already running.

use serde::Serialize;
use tauri::AppHandle;

/// Started at sign-in: stay in the tray, don't show the window.
#[cfg_attr(mobile, allow(dead_code))]
pub const BACKGROUND_ARG: &str = "--background";

/// What Settings shows.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundStatus {
    /// This device can keep Notter running in the background (desktop).
    pub supported: bool,
    /// The tray icon is there: closing the window keeps Notter running.
    pub tray: bool,
    /// Why the tray icon couldn't be added.
    pub tray_error: Option<String>,
    /// Why "open at sign-in" couldn't be set up.
    pub login_error: Option<String>,
}

/// The tray icon and "open at sign-in" as they are now, for Settings.
#[tauri::command]
pub async fn background_status(app: AppHandle) -> Result<BackgroundStatus, String> {
    #[cfg(desktop)]
    {
        Ok(desktop::status(&app))
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Ok(BackgroundStatus::default())
    }
}

/// The main window was asked to close and its page has saved the open note.
/// Quits, unless Notter keeps running in the tray (the window is hidden then).
#[tauri::command]
pub async fn close_main_window(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    desktop::closed(&app).await;
    let _ = app;
    Ok(())
}

#[cfg(desktop)]
pub use desktop::{apply, before_restart, setup, show_main, single_instance, starts_hidden};

#[cfg(desktop)]
mod desktop {
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use tauri::image::Image;
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Manager, WebviewWindow, WindowEvent, Wry};

    use super::{BACKGROUND_ARG, BackgroundStatus};
    use crate::state::AppState;

    const MAIN: &str = "main";
    const TRAY_ID: &str = "notter";
    const MENU_OPEN: &str = "tray-open";
    const MENU_QUICK_NOTE: &str = "tray-quick-note";
    const MENU_QUIT: &str = "tray-quit";
    /// After "Quit", how long the page may take to save before Notter quits anyway.
    const QUIT_TIMEOUT: Duration = Duration::from_secs(10);
    /// Left in the data folder by `before_restart`.
    const RESTART_MARKER: &str = "restarting";

    #[derive(Default)]
    struct Background {
        /// The tray icon is up, so closing the main window only hides it.
        tray: AtomicBool,
        /// Started at sign-in: the main window stays hidden until it's opened.
        hidden: AtomicBool,
        /// "Quit" was chosen: closing the main window quits.
        quitting: AtomicBool,
        status: Mutex<BackgroundStatus>,
        /// One change of the sign-in entry at a time.
        login: Mutex<()>,
    }

    fn state(app: &AppHandle) -> tauri::State<'_, Background> {
        app.state::<Background>()
    }

    fn set_status(app: &AppHandle, f: impl FnOnce(&mut BackgroundStatus)) {
        f(&mut state(app).status.lock().unwrap_or_else(|e| e.into_inner()));
    }

    pub fn status(app: &AppHandle) -> BackgroundStatus {
        app.try_state::<Background>()
            .map(|b| b.status.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default()
    }

    /// Starting Notter while it runs only shows the running copy's window
    /// (two copies would both write the notes and fight over the shortcut).
    /// Register this plugin before all others.
    pub fn single_instance() -> tauri::plugin::TauriPlugin<Wry> {
        tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Another sign-in start has nothing to show.
            if !args.iter().any(|a| a == BACKGROUND_ARG) {
                show_main(app);
            }
        })
    }

    /// Start-up: the tray icon, closing the window, starting hidden at sign-in.
    pub fn setup(app: &AppHandle) {
        app.manage(Background::default());
        set_status(app, |s| s.supported = true);
        // A failure here (can't find the app's path) must not stop the app.
        let autostart = tauri_plugin_autostart::Builder::new()
            .arg(BACKGROUND_ARG)
            .build();
        if let Err(e) = app.plugin(autostart) {
            log::warn!("open at sign-in unavailable: {e}");
        }
        // The tray menu's items (the icon itself comes and goes with the setting).
        app.on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => show_main(app),
            MENU_QUICK_NOTE => crate::capture::open(app),
            MENU_QUIT => quit(app),
            _ => {}
        });
        if let Some(main) = app.get_webview_window(MAIN) {
            let app = app.clone();
            let window = main.clone();
            main.on_window_event(move |event| {
                if let WindowEvent::CloseRequested { api, .. } = event
                    && keeps_running(&app)
                {
                    // Only hidden: its page still saves the open note, then
                    // calls `close_main_window`.
                    api.prevent_close();
                    hide(&app, &window);
                }
            });
        }
        set_tray(app);
        // After an update, a restart gets the same arguments, but should show the window.
        let restarted = marker(app).is_some_and(|m| std::fs::remove_file(m).is_ok());
        if started_at_login() && !restarted && keeps_running(app) {
            log::info!("started at sign-in: only the tray icon");
            state(app).hidden.store(true, Ordering::SeqCst);
        }
        // The sign-in entry may point to where the app used to be.
        let app = app.clone();
        std::thread::spawn(move || sync_login(&app, false));
    }

    /// After `keepRunning` or `openAtLogin` changed in Settings. `login_changed`:
    /// the user switched "open at sign-in", so the entry is written even if it
    /// looks right (that also undoes "disabled" in Windows' Startup apps).
    pub fn apply(app: &AppHandle, login_changed: bool) {
        set_tray(app);
        sync_login(app, login_changed);
    }

    /// Started at sign-in and the window isn't shown yet.
    pub fn starts_hidden(app: &AppHandle) -> bool {
        app.try_state::<Background>()
            .is_some_and(|b| b.hidden.load(Ordering::SeqCst))
    }

    /// Shows and focuses the main window (tray icon, starting Notter again, Dock icon).
    pub fn show_main(app: &AppHandle) {
        if let Some(b) = app.try_state::<Background>() {
            b.hidden.store(false, Ordering::SeqCst);
        }
        if let Some(w) = app.get_webview_window(MAIN) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }

    /// Call right before Notter restarts itself after an update: the restart
    /// gets the same arguments, and one started at sign-in would come back
    /// without its window.
    pub fn before_restart(app: &AppHandle) {
        if started_at_login()
            && let Some(m) = marker(app)
        {
            let _ = std::fs::write(m, b"");
        }
    }

    fn started_at_login() -> bool {
        std::env::args().any(|a| a == BACKGROUND_ARG)
    }

    fn marker(app: &AppHandle) -> Option<PathBuf> {
        Some(app.path().app_data_dir().ok()?.join(RESTART_MARKER))
    }

    /// Closing the main window only hides it.
    fn keeps_running(app: &AppHandle) -> bool {
        let b = state(app);
        b.tray.load(Ordering::SeqCst) && !b.quitting.load(Ordering::SeqCst)
    }

    fn hide(app: &AppHandle, window: &WebviewWindow) {
        use tauri_plugin_window_state::AppHandleExt;
        // Remember its size and place now, in case the computer shuts down
        // before Notter quits.
        if let Err(e) = app.save_window_state(crate::WINDOW_STATE) {
            log::warn!("couldn't save the window's size and place: {e}");
        }
        let _ = window.hide();
    }

    /// "Quit Notter" in the tray menu.
    fn quit(app: &AppHandle) {
        state(app).quitting.store(true, Ordering::SeqCst);
        let app = app.clone();
        std::thread::spawn(move || {
            // Closing the window lets its page save the open note; the page then
            // calls `close_main_window`, which quits.
            let closing = app
                .get_webview_window(MAIN)
                .is_some_and(|w| w.close().is_ok());
            if closing {
                std::thread::sleep(QUIT_TIMEOUT);
                log::warn!("the window didn't close in time, quitting anyway");
            }
            app.exit(0);
        });
    }

    /// See `close_main_window`.
    pub async fn closed(app: &AppHandle) {
        let (quitting, tray) = {
            let b = state(app);
            (
                b.quitting.load(Ordering::SeqCst),
                b.tray.load(Ordering::SeqCst),
            )
        };
        if quitting {
            crate::notewindows::close_all(app).await;
            app.exit(0);
        } else if tray {
            // Locked notes lock when the window closes, as they did when that quit Notter.
            let _ = crate::lock::lock_session(app.clone()).await;
        } else {
            // Quitting: notes open in their own windows save and close first.
            crate::notewindows::close_all(app).await;
            if let Some(w) = app.get_webview_window(MAIN) {
                let _ = w.destroy();
            }
        }
    }

    // ---- the tray icon ------------------------------------------------------------------

    /// Adds or removes the tray icon to match `keepRunning`. If it can't be
    /// added, closing the window quits (an app hidden with no way back would be lost).
    fn set_tray(app: &AppHandle) {
        let want = app.state::<AppState>().settings().keep_running;
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = app.clone();
        // Tray icons live on the UI thread; they're also dropped there, which removes them.
        let sent = app.run_on_main_thread(move || {
            let result = if want {
                add_tray(&handle)
            } else {
                drop(handle.remove_tray_by_id(TRAY_ID));
                Ok(())
            };
            let _ = tx.send(result);
        });
        let result = match sent {
            Ok(()) => rx.recv().unwrap_or_else(|e| Err(e.to_string())),
            Err(e) => Err(e.to_string()),
        };
        let up = want && result.is_ok();
        match &result {
            Err(e) => log::warn!("no tray icon, closing the window quits: {e}"),
            Ok(()) => log::info!("tray icon: {}", if up { "on" } else { "off" }),
        }
        state(app).tray.store(up, Ordering::SeqCst);
        set_status(app, |s| {
            s.tray = up;
            s.tray_error = result.err().map(|e| {
                format!(
                    "Couldn't add Notter to the system tray ({e}), so closing the window quits it."
                )
            });
        });
    }

    fn add_tray(app: &AppHandle) -> Result<(), String> {
        if app.tray_by_id(TRAY_ID).is_some() {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if !linux::has_appindicator() {
            return Err("this computer doesn't have libayatana-appindicator3".into());
        }
        build_tray(app).map_err(|e| e.to_string())
    }

    fn build_tray(app: &AppHandle) -> tauri::Result<()> {
        // The product name, so the development flavour says "Notter Dev".
        let name = &app.package_info().name;
        let open = MenuItem::with_id(app, MENU_OPEN, format!("Open {name}"), true, None::<&str>)?;
        let quick_note =
            MenuItem::with_id(app, MENU_QUICK_NOTE, "New Quick Note", true, None::<&str>)?;
        let separator = PredefinedMenuItem::separator(app)?;
        let quit = MenuItem::with_id(app, MENU_QUIT, format!("Quit {name}"), true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&open, &quick_note, &separator, &quit])?;
        let mut tray = TrayIconBuilder::with_id(TRAY_ID)
            .tooltip(name)
            .menu(&menu)
            // On a Mac a click shows the menu; on Windows a click opens the
            // window and the menu is on right-click. (Linux always shows the menu.)
            .show_menu_on_left_click(cfg!(target_os = "macos"))
            .on_tray_icon_event(|tray, event| {
                if !cfg!(target_os = "macos")
                    && let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                {
                    show_main(tray.app_handle());
                }
            });
        if let Some(icon) = icon(app) {
            tray = tray.icon(icon);
        }
        tray.build(app)?;
        Ok(())
    }

    /// The app icon.
    fn icon(app: &AppHandle) -> Option<Image<'static>> {
        // The 32-pixel window icon looks blurry in a Retina menu bar.
        #[cfg(target_os = "macos")]
        {
            // The test app ("Notter Dev") has its own sky-blue icon.
            if app.config().identifier.ends_with(".dev") {
                Some(tauri::include_image!("icons/dev/64x64.png"))
            } else {
                Some(tauri::include_image!("icons/64x64.png"))
            }
        }
        #[cfg(not(target_os = "macos"))]
        app.default_window_icon().map(|i| i.clone().to_owned())
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use std::ffi::{c_char, c_int, c_void};

        unsafe extern "C" {
            fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        }
        const RTLD_LAZY: c_int = 1;

        /// The tray on Linux needs libayatana-appindicator (or the older
        /// libappindicator). Making the icon without it crashes the app, so
        /// look first, for the names the tray library tries.
        pub fn has_appindicator() -> bool {
            [
                c"libayatana-appindicator3.so.1",
                c"libappindicator3.so.1",
                c"libayatana-appindicator3.so",
                c"libappindicator3.so",
            ]
            .iter()
            // SAFETY: only loads the library (kept loaded: the tray uses it next).
            .any(|name| !unsafe { dlopen(name.as_ptr(), RTLD_LAZY) }.is_null())
        }
    }

    // ---- open at sign-in ---------------------------------------------------------------

    /// Makes the system's "open at sign-in" entry match the settings and
    /// remembers any problem for Settings.
    fn sync_login(app: &AppHandle, changed: bool) {
        let b = state(app);
        let _one_at_a_time = b.login.lock().unwrap_or_else(|e| e.into_inner());
        let s = app.state::<AppState>().settings();
        let result = login::sync(app, s.keep_running && s.open_at_login, changed);
        if let Err(e) = &result {
            log::warn!("open at sign-in: {e}");
        }
        set_status(app, |s| s.login_error = result.err());
    }

    mod login {
        use tauri::{AppHandle, Manager};
        use tauri_plugin_autostart::AutoLaunchManager;

        /// `changed`: the user just switched it in Settings, so it's written
        /// even if it looks right. Otherwise only a missing or stale entry (the
        /// app has moved) is written again.
        pub fn sync(app: &AppHandle, on: bool, changed: bool) -> Result<(), String> {
            let Some(entry) = app.try_state::<AutoLaunchManager>() else {
                if on {
                    return Err("Opening at sign-in isn't available on this computer.".into());
                }
                return Ok(());
            };
            if !on {
                if changed || entry.is_enabled().unwrap_or(false) {
                    entry.disable().map_err(|e| {
                        format!("Couldn't stop Notter from opening when you sign in: {e}")
                    })?;
                    log::info!("open at sign-in: off");
                }
                return Ok(());
            }
            let name = &app.package_info().name;
            let enable = || {
                entry
                    .enable()
                    .map_err(|e| format!("Couldn't set Notter to open when you sign in: {e}"))
            };
            #[cfg(windows)]
            {
                let wanted = win::command()?;
                let current = win::entry(name);
                if changed || current.is_none() {
                    enable()?;
                    win::write(name, &wanted)?;
                } else if current.as_deref() != Some(wanted.as_str()) {
                    // Moved: only the path (an "off" in Startup apps stays off).
                    win::write(name, &wanted)?;
                }
            }
            #[cfg(not(windows))]
            if changed || !up_to_date(name) {
                enable()?;
            }
            log::info!("open at sign-in: on");
            Ok(())
        }

        /// The plugin's entry (~/Library/LaunchAgents/<name>.plist) starts this
        /// copy of the app. Writing it again when nothing changed would make
        /// macOS announce "Background Items Added" at every start.
        #[cfg(target_os = "macos")]
        fn up_to_date(name: &str) -> bool {
            let (Some(home), Ok(exe)) = (
                std::env::var_os("HOME"),
                std::env::current_exe().and_then(|p| p.canonicalize()),
            ) else {
                return false;
            };
            let plist = std::path::Path::new(&home)
                .join("Library/LaunchAgents")
                .join(format!("{name}.plist"));
            std::fs::read_to_string(plist)
                .is_ok_and(|s| s.contains(&format!("<string>{}</string>", exe.display())))
        }

        /// Linux: writing the ~/.config/autostart file again is harmless.
        #[cfg(target_os = "linux")]
        fn up_to_date(_name: &str) -> bool {
            false
        }

        /// Windows keeps the entry in the registry ("Run"). The plugin leaves the
        /// program's path without quotes, and with a space in it ("Notter
        /// Dev.exe", C:\Users\Jane Doe\…) Windows drops `--background`.
        #[cfg(windows)]
        mod win {
            use windows_registry::CURRENT_USER;

            const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

            /// What Windows should run at sign-in.
            pub fn command() -> Result<String, String> {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                Ok(format!(
                    "\"{}\" {}",
                    exe.display(),
                    crate::background::BACKGROUND_ARG
                ))
            }

            pub fn entry(name: &str) -> Option<String> {
                CURRENT_USER.open(RUN).and_then(|k| k.get_string(name)).ok()
            }

            pub fn write(name: &str, command: &str) -> Result<(), String> {
                CURRENT_USER
                    .create(RUN)
                    .and_then(|k| k.set_string(name, command))
                    .map_err(|e| format!("Couldn't set Notter to open when you sign in: {e}"))
            }
        }
    }
}
