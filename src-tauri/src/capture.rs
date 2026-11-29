//! Quick capture.
//!
//! Desktop: a system-wide shortcut (Settings → General, default Ctrl+Alt+N /
//! ⌥⌘N) opens a small "Quick Note" window. It's the same frontend loaded with
//! `?capture=1`, which shows only a text box and a folder picker. The window is
//! created once, hidden, a few seconds after start-up (so it never slows the
//! main window down), and after that it's only shown and hidden, so it opens
//! instantly. Closing the main window quits the app, unless Notter keeps
//! running in the tray (see background.rs), so the shortcut keeps working.
//!
//! Android: text shared to Notter from another app ("Share → Notter") becomes
//! a note (see `ShareInbox` in gen/android/.../NotterPlugin.kt).

use notter_core::NoteMeta;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::settings::Settings;
use crate::state::AppState;

/// Label of the Quick Note window.
#[cfg_attr(mobile, allow(dead_code))]
pub const LABEL: &str = "capture";
/// Default shortcut: Ctrl+Alt+N on Windows and Linux, ⌥⌘N on a Mac.
pub const DEFAULT_SHORTCUT: &str = "CmdOrCtrl+Alt+N";
/// Event sent to the Quick Note window each time it opens (it clears itself).
#[cfg(desktop)]
const OPEN_EVENT: &str = "capture-open";

/// What Settings shows about the shortcut.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    /// This device has system-wide shortcuts (desktop).
    pub supported: bool,
    /// The shortcut is turned on in Settings.
    pub enabled: bool,
    /// The shortcut as saved (in standard spelling when it's valid).
    pub shortcut: String,
    /// The shortcut works right now.
    pub registered: bool,
    /// Why it doesn't (not a valid shortcut, used by another app, …).
    pub error: Option<String>,
}

// ---- shortcut strings ---------------------------------------------------------------

/// Checks a shortcut from Settings ("ctrl + alt + n", "CmdOrCtrl+Alt+N", …) and
/// returns it in standard spelling: modifiers in a fixed order, then one key
/// ("CmdOrCtrl+Alt+N"). Errors are messages for the user.
#[cfg_attr(mobile, allow(dead_code))]
pub fn normalize_shortcut(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Type a shortcut, for example Ctrl+Alt+N.".into());
    }
    let parts: Vec<&str> = input.split('+').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err("Write a shortcut as keys joined with “+”, for example Ctrl+Alt+N.".into());
    }
    let (key, mods) = parts.split_last().expect("at least one part");
    let (mut cmd_or_ctrl, mut ctrl, mut sup, mut alt, mut shift) =
        (false, false, false, false, false);
    for m in mods {
        match modifier(m) {
            Some(Mod::CmdOrCtrl) => cmd_or_ctrl = true,
            Some(Mod::Ctrl) => ctrl = true,
            Some(Mod::Super) => sup = true,
            Some(Mod::Alt) => alt = true,
            Some(Mod::Shift) => shift = true,
            None if key_name(m).is_some() => {
                return Err(format!(
                    "Use one key after Ctrl, Alt, Shift or Cmd (“{m}” and “{key}” are both keys)."
                ));
            }
            None => {
                return Err(format!(
                    "“{m}” isn't a modifier key. Use Ctrl, Alt, Shift or Cmd."
                ));
            }
        }
    }
    let Some(key) = key_name(key) else {
        return Err(if modifier(key).is_some() {
            "Add a key after the modifiers, for example Ctrl+Alt+N.".into()
        } else {
            format!("“{key}” can't be used in a shortcut. Use a letter, a digit or a key like F8.")
        });
    };
    // A shortcut without Ctrl, Alt or Cmd would take that key away from every
    // app (Shift+N couldn't type a capital N any more). F13–F24 are fine alone.
    let high_f_key = key
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| n >= 13);
    if !(cmd_or_ctrl || ctrl || sup || alt) && !high_f_key {
        return Err(
            "Add Ctrl, Alt or Cmd, so the shortcut doesn't get in the way of normal typing.".into(),
        );
    }
    let mut out: Vec<&str> = Vec::new();
    for (on, name) in [
        (cmd_or_ctrl, "CmdOrCtrl"),
        (ctrl, "Ctrl"),
        (sup, "Super"),
        (alt, "Alt"),
        (shift, "Shift"),
    ] {
        if on {
            out.push(name);
        }
    }
    out.push(&key);
    Ok(out.join("+"))
}

#[cfg_attr(mobile, allow(dead_code))]
enum Mod {
    CmdOrCtrl,
    Ctrl,
    Super,
    Alt,
    Shift,
}

#[cfg_attr(mobile, allow(dead_code))]
fn modifier(token: &str) -> Option<Mod> {
    Some(match token.to_ascii_lowercase().as_str() {
        "cmdorctrl" | "cmdorcontrol" | "commandorcontrol" | "commandorctrl" | "mod" => {
            Mod::CmdOrCtrl
        }
        "ctrl" | "control" => Mod::Ctrl,
        "cmd" | "command" | "super" | "meta" | "win" | "windows" => Mod::Super,
        "alt" | "option" | "opt" => Mod::Alt,
        "shift" => Mod::Shift,
        _ => return None,
    })
}

/// The standard name of a key ("n" → "N", "esc" → "Escape"), or None if it
/// can't be used. Every name returned here is understood by the shortcut plugin.
#[cfg_attr(mobile, allow(dead_code))]
fn key_name(token: &str) -> Option<String> {
    let up = token.trim().to_ascii_uppercase();
    // Letters and digits: "N", "KeyN", "7", "Digit7".
    let bare = up
        .strip_prefix("KEY")
        .or_else(|| up.strip_prefix("DIGIT"))
        .filter(|rest| rest.len() == 1)
        .unwrap_or(&up);
    if let [c] = bare.as_bytes()
        && c.is_ascii_alphanumeric()
    {
        return Some(char::from(*c).to_string());
    }
    if let Some(n) = up.strip_prefix('F')
        && !n.starts_with('0')
        && let Ok(n) = n.parse::<u8>()
    {
        return (1..=24).contains(&n).then(|| format!("F{n}"));
    }
    for prefix in ["NUMPAD", "NUM"] {
        if let Some(d) = up.strip_prefix(prefix)
            && d.len() == 1
            && d.chars().all(|c| c.is_ascii_digit())
        {
            return Some(format!("Num{d}"));
        }
    }
    let name = match up.as_str() {
        "SPACE" | "SPACEBAR" => "Space",
        "ENTER" | "RETURN" => "Enter",
        "TAB" => "Tab",
        "BACKSPACE" => "Backspace",
        "DELETE" | "DEL" => "Delete",
        "INSERT" | "INS" => "Insert",
        "HOME" => "Home",
        "END" => "End",
        "PAGEUP" | "PGUP" => "PageUp",
        "PAGEDOWN" | "PGDN" | "PGDOWN" => "PageDown",
        "UP" | "ARROWUP" => "Up",
        "DOWN" | "ARROWDOWN" => "Down",
        "LEFT" | "ARROWLEFT" => "Left",
        "RIGHT" | "ARROWRIGHT" => "Right",
        "ESCAPE" | "ESC" => "Escape",
        "-" | "MINUS" => "Minus",
        "=" | "EQUAL" | "EQUALS" => "Equal",
        "[" | "BRACKETLEFT" => "BracketLeft",
        "]" | "BRACKETRIGHT" => "BracketRight",
        "\\" | "BACKSLASH" => "Backslash",
        ";" | "SEMICOLON" => "Semicolon",
        "'" | "QUOTE" => "Quote",
        "," | "COMMA" => "Comma",
        "." | "PERIOD" => "Period",
        "/" | "SLASH" => "Slash",
        "`" | "BACKQUOTE" => "Backquote",
        _ => return None,
    };
    Some(name.into())
}

// ---- plain text -> note Markdown ----------------------------------------------------

/// How the editor writes an empty line (an empty paragraph).
const EMPTY_LINE: &str = "&nbsp;";

/// Plain text (typed in the Quick Note box or shared from another app) as note
/// Markdown, the way the editor would store the same lines typed into a note:
/// each line is its own paragraph (the first one is the title), an empty line
/// is an empty paragraph, and lists, quotes, tables and code blocks stay
/// together. Returns "" for blank text.
///
/// The frontend has the same function (`captureMarkdown` in src/lib/capture.ts);
/// keep them in step.
pub fn text_to_markdown(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let (Some(start), Some(end)) = (
        lines.iter().position(|l| !l.is_empty()),
        lines.iter().rposition(|l| !l.is_empty()),
    ) else {
        return String::new();
    };
    let mut blocks: Vec<String> = Vec::new();
    // Lines of the list / quote / table / code block being collected.
    let mut group: Vec<&str> = Vec::new();
    let mut group_kind = Block::Text;
    let mut in_fence = false;
    let flush = |blocks: &mut Vec<String>, group: &mut Vec<&str>| {
        if !group.is_empty() {
            blocks.push(group.join("\n"));
            group.clear();
        }
    };
    for &line in &lines[start..=end] {
        if in_fence {
            group.push(line);
            if is_fence(line) {
                in_fence = false;
                flush(&mut blocks, &mut group);
            }
            continue;
        }
        if line.is_empty() {
            flush(&mut blocks, &mut group);
            // Several empty lines in a row count as one.
            if blocks.last().is_none_or(|b| b != EMPTY_LINE) {
                blocks.push(EMPTY_LINE.into());
            }
            continue;
        }
        if is_fence(line) {
            flush(&mut blocks, &mut group);
            group.push(line);
            in_fence = true;
            continue;
        }
        match block_kind(line) {
            Block::Text => {
                flush(&mut blocks, &mut group);
                blocks.push(line.trim_start().to_string());
            }
            kind => {
                if kind != group_kind {
                    flush(&mut blocks, &mut group);
                }
                group_kind = kind;
                group.push(line);
            }
        }
    }
    flush(&mut blocks, &mut group);
    let mut md = blocks.join("\n\n");
    md.push('\n');
    md
}

#[derive(Clone, Copy, PartialEq)]
enum Block {
    Text,
    List,
    Quote,
    Table,
}

fn is_fence(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("```") || l.starts_with("~~~")
}

/// Lines that belong together with the next line of the same kind.
fn block_kind(line: &str) -> Block {
    let l = line.trim_start();
    let digits = l.chars().take_while(|c| c.is_ascii_digit()).count();
    if l.starts_with('>') {
        Block::Quote
    } else if l.starts_with('|') {
        Block::Table
    } else if l.starts_with("- ")
        || l.starts_with("* ")
        || l.starts_with("+ ")
        || l == "-"
        || l == "*"
        || (digits > 0
            && digits <= 9
            && (l[digits..].starts_with(". ") || l[digits..].starts_with(") ")))
    {
        Block::List
    } else {
        Block::Text
    }
}

/// Text shared from another app as note Markdown. The title is the share's
/// subject when there is one (browsers send the page title), else the host of
/// a link when the text is only a link ("youtube.com"), else the text's first
/// line. None when there's nothing to save.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn shared_note(text: &str, subject: Option<&str>) -> Option<String> {
    let text = text.trim();
    let subject = subject
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty());
    let first_line = text.lines().next().unwrap_or("").trim();
    let title = match subject {
        // The text already starts with it.
        Some(s) if s.eq_ignore_ascii_case(first_line) => None,
        Some(s) => Some(s),
        None => url_host(text),
    };
    let md = match title {
        Some(t) if text.is_empty() => text_to_markdown(&t),
        Some(t) => text_to_markdown(&format!("{t}\n{text}")),
        None => text_to_markdown(text),
    };
    (!md.is_empty()).then_some(md)
}

/// "example.com" for text that is only a web link ("https://www.example.com/a?b").
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn url_host(text: &str) -> Option<String> {
    if text.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let rest = ["https://", "http://"]
        .iter()
        .find_map(|p| lower.strip_prefix(p).map(|_| &text[p.len()..]))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = if let Some(v6) = host_port.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    (!host.is_empty()).then(|| host.to_string())
}

// ---- commands ----------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureInit {
    settings: Settings,
    folders: Vec<String>,
    platform: &'static str,
    /// False until a notes folder is chosen (first run).
    has_library: bool,
}

/// What the Quick Note window needs each time it opens.
#[tauri::command]
pub async fn capture_init(state: State<'_, AppState>) -> Result<CaptureInit, String> {
    let folders = match state.library() {
        Ok(lib) => Some(lib.lock().map_err(|e| e.to_string())?.folders()),
        Err(_) => None,
    };
    Ok(CaptureInit {
        settings: state.settings(),
        has_library: folders.is_some(),
        folders: folders.unwrap_or_default(),
        platform: std::env::consts::OS,
    })
}

/// The shortcut's state, for Settings.
#[tauri::command]
pub async fn capture_status(app: AppHandle) -> Result<CaptureStatus, String> {
    #[cfg(desktop)]
    {
        Ok(desktop::status(&app))
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Ok(CaptureStatus::default())
    }
}

/// Applies the shortcut settings (call after changing `captureShortcut` or
/// `captureEnabled`). `pause: true` turns the shortcut off for now without
/// changing Settings (while the user records a new one).
#[tauri::command]
pub async fn capture_reregister(
    app: AppHandle,
    pause: Option<bool>,
) -> Result<CaptureStatus, String> {
    #[cfg(desktop)]
    {
        let status = if pause.unwrap_or(false) {
            desktop::pause(&app)
        } else {
            desktop::apply(&app)
        };
        if status.enabled {
            desktop::preload(&app, std::time::Duration::ZERO);
        } else {
            // Turned off: free the hidden window ("New Quick Note" makes it again when needed).
            desktop::unload(&app);
        }
        Ok(status)
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, pause);
        Ok(CaptureStatus::default())
    }
}

/// Opens the Quick Note window ("New Quick Note" in the command list).
#[tauri::command]
pub async fn capture_open(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    {
        desktop::open(&app);
        Ok(())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("Quick Note isn't available on this device.".into())
    }
}

/// The Quick Note page has loaded (shows the window if it was opened meanwhile).
#[tauri::command]
pub async fn capture_ready(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    desktop::ready(&app);
    let _ = app;
    Ok(())
}

/// Hides the Quick Note window. `saved_id`: the note it just created, so the
/// main window's note list shows it.
#[tauri::command]
pub async fn capture_close(app: AppHandle, saved_id: Option<String>) -> Result<(), String> {
    if let Some(id) = saved_id {
        use tauri::Emitter;
        let changes = notter_core::Changes {
            changed: vec![id],
            removed: Vec::new(),
            // The note may have created its folder.
            folders_changed: true,
        };
        let _ = app.emit_to("main", crate::state::LIBRARY_CHANGED, changes);
    }
    #[cfg(desktop)]
    if let Some(w) = app.get_webview_window(LABEL) {
        w.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Android: saves text shared to Notter from other apps as notes (in the
/// Quick Note folder) and returns them. Each share is handed over only once.
#[tauri::command]
pub async fn take_share(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<NoteMeta>, String> {
    #[cfg(target_os = "android")]
    {
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Shared {
            text: String,
            subject: Option<String>,
        }
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Shares {
            shares: Vec<Shared>,
        }
        let handle = app
            .state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone();
        android::listen_for_shares(&app, &handle).await;
        let shares: Shares = handle
            .run_mobile_plugin_async("takeShares", ())
            .await
            .map_err(|e| e.to_string())?;
        let notes: Vec<String> = shares
            .shares
            .iter()
            .filter_map(|s| shared_note(&s.text, s.subject.as_deref()))
            .collect();
        if notes.is_empty() {
            return Ok(Vec::new());
        }
        let mut folder = state.settings().capture_folder;
        let lib = state.library()?;
        let mut lib = lib.lock().map_err(|e| e.to_string())?;
        // Like the Quick Note window: a folder that's gone means the top level.
        if !folder.is_empty() && !lib.folders().contains(&folder) {
            folder.clear();
        }
        let mut created = Vec::new();
        for md in notes {
            created.push(lib.create(&folder, &md).map_err(|e| e.to_string())?);
        }
        drop(lib);
        state.sync.edited();
        Ok(created)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, state);
        Ok(Vec::new())
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, Emitter};

    /// Event telling the UI that something was shared to Notter while it's open.
    const SHARE_EVENT: &str = "share-received";

    /// Asks NotterPlugin (once) to tell us about shares that arrive while the
    /// app runs; the UI then calls `take_share`. (The UI also checks whenever
    /// the app comes back to the screen, so this is only a faster path.)
    pub async fn listen_for_shares(
        app: &AppHandle,
        handle: &tauri::plugin::PluginHandle<tauri::Wry>,
    ) {
        static LISTENING: AtomicBool = AtomicBool::new(false);
        if LISTENING.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = app.clone();
        let channel = tauri::ipc::Channel::<serde_json::Value>::new(move |_| {
            let _ = app.emit(SHARE_EVENT, ());
            Ok(())
        });
        let args = serde_json::json!({ "event": "share", "handler": channel });
        if let Err(e) = handle
            .run_mobile_plugin_async::<serde_json::Value>("registerListener", args)
            .await
        {
            log::warn!("can't listen for shared text: {e}");
            LISTENING.store(false, Ordering::SeqCst);
        }
    }
}

// ---- desktop: the shortcut and the window ----------------------------------------------

/// Desktop start-up: the shortcut, and the hidden Quick Note window a little later.
#[cfg(desktop)]
pub fn setup(app: &AppHandle) {
    desktop::setup(app);
}

/// Opens the Quick Note window, like the shortcut (also "New Quick Note" in the tray menu).
#[cfg(desktop)]
pub fn open(app: &AppHandle) {
    desktop::open(app);
}

/// Quick Note window: Esc, closing it and saving only hide it.
#[cfg(desktop)]
mod desktop {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use tauri::{
        AppHandle, Emitter, Manager, PhysicalPosition, Webview, WebviewUrl, WebviewWindow,
        WebviewWindowBuilder, WindowEvent,
    };
    use tauri_plugin_global_shortcut::{GlobalShortcut, Shortcut, ShortcutState};

    use super::{CaptureStatus, LABEL, OPEN_EVENT, normalize_shortcut};
    use crate::state::AppState;

    const WIDTH: f64 = 460.0;
    const HEIGHT: f64 = 300.0;
    /// The hidden window is made this long after the main window appeared.
    const PRELOAD_DELAY: Duration = Duration::from_secs(2);

    #[derive(Default)]
    struct Capture {
        status: Mutex<CaptureStatus>,
        /// The page in the window has loaded.
        ready: AtomicBool,
        /// Opened before the page finished loading: show it once it has.
        show_when_ready: AtomicBool,
        /// Only one thread creates the window.
        creating: Mutex<()>,
    }

    pub fn setup(app: &AppHandle) {
        app.manage(Capture::default());
        let plugin = tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    open(app);
                }
            })
            .build();
        // A failure here (no way to listen for shortcuts) must not stop the app.
        if let Err(e) = app.plugin(plugin) {
            log::warn!("global shortcuts unavailable: {e}");
        }
        let status = apply(app);
        if status.enabled {
            preload(app, PRELOAD_DELAY);
        }
        // Quitting (the main window really closes) also closes the hidden Quick Note window.
        if let Some(main) = app.get_webview_window("main") {
            let app = app.clone();
            main.on_window_event(move |event| {
                if let WindowEvent::Destroyed = event
                    && let Some(w) = app.get_webview_window(LABEL)
                {
                    std::thread::spawn(move || {
                        let _ = w.destroy();
                    });
                }
            });
        }
    }

    pub fn status(app: &AppHandle) -> CaptureStatus {
        app.state::<Capture>()
            .status
            .lock()
            .expect("capture status")
            .clone()
    }

    fn set_status(app: &AppHandle, status: CaptureStatus) -> CaptureStatus {
        *app.state::<Capture>()
            .status
            .lock()
            .expect("capture status") = status.clone();
        status
    }

    /// (Re-)registers the shortcut from Settings. Never fails: problems end up in the status.
    pub fn apply(app: &AppHandle) -> CaptureStatus {
        let settings = app.state::<AppState>().settings();
        let mut status = CaptureStatus {
            supported: true,
            enabled: settings.capture_enabled,
            shortcut: settings.capture_shortcut.clone(),
            registered: false,
            error: None,
        };
        let Some(shortcuts) = app.try_state::<GlobalShortcut<tauri::Wry>>() else {
            status.error = Some("System-wide shortcuts aren't available on this computer.".into());
            return set_status(app, status);
        };
        if let Err(e) = shortcuts.unregister_all() {
            log::warn!("couldn't remove the old quick note shortcut: {e}");
        }
        if settings.capture_enabled {
            match normalize_shortcut(&settings.capture_shortcut) {
                Err(e) => status.error = Some(e),
                Ok(canonical) => {
                    status.shortcut = canonical.clone();
                    match canonical.parse::<Shortcut>() {
                        Err(e) => status.error = Some(format!("“{canonical}” can't be used: {e}")),
                        Ok(shortcut) => match shortcuts.register(shortcut) {
                            Ok(()) => status.registered = true,
                            Err(e) => status.error = Some(register_error(&e.to_string())),
                        },
                    }
                }
            }
        }
        match &status.error {
            Some(e) => log::warn!("quick note shortcut {}: {e}", status.shortcut),
            None if status.registered => log::info!("quick note shortcut: {}", status.shortcut),
            None => log::info!("quick note shortcut is off"),
        }
        set_status(app, status)
    }

    /// Turns the shortcut off for a moment (while Settings records a new one).
    pub fn pause(app: &AppHandle) -> CaptureStatus {
        if let Some(shortcuts) = app.try_state::<GlobalShortcut<tauri::Wry>>() {
            let _ = shortcuts.unregister_all();
        }
        let mut status = status(app);
        status.registered = false;
        status.error = None;
        set_status(app, status)
    }

    fn register_error(e: &str) -> String {
        if e.to_ascii_lowercase().contains("already registered") {
            "Another app already uses this shortcut. Choose a different one.".into()
        } else {
            format!("Couldn't turn on the shortcut: {e}")
        }
    }

    /// Makes the hidden window in the background, `delay` after the main window
    /// is on screen (so it never competes with the app's start-up), unless it exists.
    pub fn preload(app: &AppHandle, delay: Duration) {
        if app.get_webview_window(LABEL).is_some() {
            return;
        }
        let app = app.clone();
        std::thread::spawn(move || {
            if let Some(main) = app.get_webview_window("main") {
                // The main window shows itself once its first screen is drawn
                // (not when Notter started at sign-in: then there's nothing to wait for).
                for _ in 0..240 {
                    if main.is_visible().unwrap_or(true) || crate::background::starts_hidden(&app) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            std::thread::sleep(delay);
            if let Err(e) = ensure(&app) {
                log::warn!("couldn't make the quick note window: {e}");
            }
        });
    }

    /// Closes the Quick Note window if it's hidden (frees its memory).
    pub fn unload(app: &AppHandle) {
        let capture = app.state::<Capture>();
        let _one_at_a_time = capture.creating.lock().expect("capture lock");
        if let Some(w) = app.get_webview_window(LABEL)
            && !w.is_visible().unwrap_or(true)
        {
            capture.ready.store(false, Ordering::SeqCst);
            let _ = w.destroy();
        }
    }

    /// The Quick Note window, created (hidden) if needed. Call from a background
    /// thread: creating a window on the UI thread can deadlock on Windows.
    fn ensure(app: &AppHandle) -> tauri::Result<WebviewWindow> {
        let capture = app.state::<Capture>();
        let _one_at_a_time = capture.creating.lock().expect("capture lock");
        if let Some(w) = app.get_webview_window(LABEL) {
            return Ok(w);
        }
        let started = Instant::now();
        capture.ready.store(false, Ordering::SeqCst);
        let url = WebviewUrl::App("index.html?capture=1".into());
        let w = WebviewWindowBuilder::new(app, LABEL, url)
            .title("Quick Note")
            .inner_size(WIDTH, HEIGHT)
            .min_inner_size(320.0, 200.0)
            .resizable(true)
            .minimizable(false)
            .maximizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible(false)
            // Lets text be dragged into the box (like the main window).
            .disable_drag_drop_handler()
            .build()?;
        let win = w.clone();
        w.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = win.hide();
            }
        });
        log::info!(
            "quick note window made in {} ms",
            started.elapsed().as_millis()
        );
        Ok(w)
    }

    /// Opens the Quick Note window (the shortcut, or "New Quick Note"). Returns at once.
    pub fn open(app: &AppHandle) {
        let app = app.clone();
        // The shortcut arrives on the UI thread on Windows; do the work elsewhere.
        std::thread::spawn(move || {
            if let Err(e) = open_now(&app) {
                log::warn!("couldn't open the quick note window: {e}");
            }
        });
    }

    fn open_now(app: &AppHandle) -> tauri::Result<()> {
        let started = Instant::now();
        let w = ensure(app)?;
        if w.is_visible().unwrap_or(false) {
            // Already open: bring it back as it is (keeps what's typed).
            show(&w);
            return Ok(());
        }
        place(app, &w);
        let capture = app.state::<Capture>();
        if capture.ready.load(Ordering::SeqCst) {
            // Clears the box and loads the folders again.
            let _ = app.emit_to(LABEL, OPEN_EVENT, ());
            show(&w);
        } else {
            // Still loading: `ready` shows it.
            capture.show_when_ready.store(true, Ordering::SeqCst);
            if capture.ready.load(Ordering::SeqCst)
                && capture.show_when_ready.swap(false, Ordering::SeqCst)
            {
                show(&w);
            }
        }
        log::info!("quick note opened in {} ms", started.elapsed().as_millis());
        Ok(())
    }

    /// The page in the window has loaded.
    pub fn ready(app: &AppHandle) {
        let capture = app.state::<Capture>();
        capture.ready.store(true, Ordering::SeqCst);
        if capture.show_when_ready.swap(false, Ordering::SeqCst)
            && let Some(w) = app.get_webview_window(LABEL)
        {
            show(&w);
        }
    }

    fn show(w: &WebviewWindow) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        // Keyboard focus into the page, so typing works right away.
        let _ = AsRef::<Webview>::as_ref(w).set_focus();
    }

    /// Centres the window on the screen the mouse is on.
    fn place(app: &AppHandle, w: &WebviewWindow) {
        let monitor = app
            .cursor_position()
            .ok()
            .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| w.current_monitor().ok().flatten())
            .or_else(|| app.primary_monitor().ok().flatten());
        let Some(monitor) = monitor else {
            let _ = w.center();
            return;
        };
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        // The window's size in logical pixels. A window that was never shown
        // can report 0 (Linux), so fall back to the size it was made with.
        let own = w.scale_factor().ok().filter(|s| *s > 0.0).unwrap_or(1.0);
        let (lw, lh) = [w.outer_size(), w.inner_size()]
            .into_iter()
            .flatten()
            .map(|s| (s.width as f64 / own, s.height as f64 / own))
            .find(|(lw, lh)| *lw >= 100.0 && *lh >= 100.0)
            .unwrap_or((WIDTH, HEIGHT));
        // …and in pixels of the screen it goes to (screens can have different scaling).
        let (width, height) = (lw * scale, lh * scale);
        let x = area.position.x + ((area.size.width as f64 - width) / 2.0).max(0.0) as i32;
        let y = area.position.y + ((area.size.height as f64 - height) / 2.0).max(0.0) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_normalised() {
        let ok = |s: &str| normalize_shortcut(s).unwrap();
        assert_eq!(ok(DEFAULT_SHORTCUT), "CmdOrCtrl+Alt+N");
        assert_eq!(ok("  ctrl + alt + n "), "Ctrl+Alt+N");
        assert_eq!(ok("Alt+CommandOrControl+KeyN"), "CmdOrCtrl+Alt+N");
        assert_eq!(ok("shift+option+cmd+space"), "Super+Alt+Shift+Space");
        assert_eq!(ok("Mod+Shift+Digit7"), "CmdOrCtrl+Shift+7");
        assert_eq!(ok("Ctrl+Alt+F8"), "Ctrl+Alt+F8");
        assert_eq!(ok("F13"), "F13");
        assert_eq!(ok("Shift+F24"), "Shift+F24");
        assert_eq!(ok("Ctrl+Ctrl+esc"), "Ctrl+Escape");
        assert_eq!(ok("Win+ArrowUp"), "Super+Up");
        assert_eq!(ok("Alt+num5"), "Alt+Num5");
        assert_eq!(ok("Ctrl+Alt+;"), "Ctrl+Alt+Semicolon");
        assert_eq!(ok("Control+Alt+PgDn"), "Ctrl+Alt+PageDown");
    }

    #[test]
    fn bad_shortcuts_explain_why() {
        let err = |s: &str| normalize_shortcut(s).unwrap_err();
        assert!(err("").contains("Type a shortcut"));
        assert!(err("   ").contains("Type a shortcut"));
        assert!(err("Ctrl++N").contains("joined with"));
        assert!(err("Ctrl+Alt+").contains("joined with"));
        assert!(err("Ctrl+Alt").contains("Add a key"));
        assert!(err("Hyper+N").contains("isn't a modifier"));
        assert!(err("Ctrl+A+B").contains("one key"));
        assert!(err("Ctrl+Alt+Ñ").contains("can't be used"));
        assert!(err("Ctrl+F25").contains("can't be used"));
        assert!(err("Ctrl+F0").contains("can't be used"));
        assert!(err("N").contains("Add Ctrl"));
        assert!(err("Shift+N").contains("Add Ctrl"));
        assert!(err("F5").contains("Add Ctrl"));
    }

    /// Every spelling we produce is understood by the shortcut plugin.
    #[cfg(desktop)]
    #[test]
    fn normalised_shortcuts_parse() {
        use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};
        let parse = |s: &str| normalize_shortcut(s).unwrap().parse::<Shortcut>().unwrap();
        let default = parse(DEFAULT_SHORTCUT);
        let cmd_or_ctrl = if cfg!(target_os = "macos") {
            Modifiers::SUPER
        } else {
            Modifiers::CONTROL
        };
        assert_eq!(
            default,
            Shortcut::new(Some(cmd_or_ctrl | Modifiers::ALT), Code::KeyN)
        );
        let keys = [
            "A",
            "Z",
            "0",
            "9",
            "F1",
            "F24",
            "Num0",
            "Space",
            "Enter",
            "Tab",
            "Backspace",
            "Delete",
            "Insert",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "Up",
            "Down",
            "Left",
            "Right",
            "Escape",
            "Minus",
            "Equal",
            "BracketLeft",
            "BracketRight",
            "Backslash",
            "Semicolon",
            "Quote",
            "Comma",
            "Period",
            "Slash",
            "Backquote",
        ];
        for key in keys {
            parse(&format!("CmdOrCtrl+Ctrl+Super+Alt+Shift+{key}"));
        }
    }

    #[test]
    fn typed_text_becomes_markdown() {
        assert_eq!(text_to_markdown(""), "");
        assert_eq!(text_to_markdown(" \n\n  \n"), "");
        assert_eq!(text_to_markdown("Just a title"), "Just a title\n");
        // Each line is a paragraph, like lines typed in the editor.
        assert_eq!(
            text_to_markdown("\n\n  Groceries  \nmilk\n   eggs\n\n\n"),
            "Groceries\n\nmilk\n\neggs\n"
        );
        // An empty line stays an empty line (several count as one).
        assert_eq!(
            text_to_markdown("Title\r\n\r\nOne paragraph.\r\n\r\n\r\nAnother."),
            "Title\n\n&nbsp;\n\nOne paragraph.\n\n&nbsp;\n\nAnother.\n"
        );
        // Lists, quotes, tables and code stay together.
        assert_eq!(
            text_to_markdown(
                "Todo\n- [ ] milk\n- [ ] eggs\n  * nested\nthen\n> quote\n> more\nend"
            ),
            "Todo\n\n- [ ] milk\n- [ ] eggs\n  * nested\n\nthen\n\n> quote\n> more\n\nend\n"
        );
        assert_eq!(
            text_to_markdown(
                "T\n1. one\n2) two\n# Head\n#tag line\n| a | b |\n|---|---|\n| 1 | 2 |"
            ),
            "T\n\n1. one\n2) two\n\n# Head\n\n#tag line\n\n| a | b |\n|---|---|\n| 1 | 2 |\n"
        );
        assert_eq!(
            text_to_markdown("Code\n```\na\n\n  b\n```\nx"),
            "Code\n\n```\na\n\n  b\n```\n\nx\n"
        );
        assert_eq!(text_to_markdown("T\n- a\n> q"), "T\n\n- a\n\n> q\n");
    }

    #[test]
    fn shares_get_a_title() {
        let note = |t: &str, s: Option<&str>| shared_note(t, s);
        assert_eq!(note("", None), None);
        assert_eq!(note("  \n ", Some("  ")), None);
        // Browsers: page title as subject, link as text.
        assert_eq!(
            note("https://example.com/a/b?c=d", Some("An  Example\nPage")),
            Some("An Example Page\n\nhttps://example.com/a/b?c=d\n".into())
        );
        // Only a link: its host is the title.
        assert_eq!(
            note(" https://www.YouTube.com/watch?v=x \n", None),
            Some("youtube.com\n\nhttps://www.YouTube.com/watch?v=x\n".into())
        );
        assert_eq!(
            note("http://user@[::1]:8080/x", None),
            Some("::1\n\nhttp://user@[::1]:8080/x\n".into())
        );
        assert_eq!(
            note("HTTPS://Sub.Example.org:443", None),
            Some("sub.example.org\n\nHTTPS://Sub.Example.org:443\n".into())
        );
        // Plain text: the first line is the title.
        assert_eq!(
            note("Look at this https://example.com\nsecond line", None),
            Some("Look at this https://example.com\n\nsecond line\n".into())
        );
        assert_eq!(
            note("ftp://example.com/file", None),
            Some("ftp://example.com/file\n".into())
        );
        // A subject that's already the first line isn't repeated.
        assert_eq!(
            note("Meeting notes\nAgenda", Some("meeting NOTES")),
            Some("Meeting notes\n\nAgenda\n".into())
        );
        // A subject without text.
        assert_eq!(
            note("", Some("Only a subject")),
            Some("Only a subject\n".into())
        );
        // Multi-line text keeps its lines (and its empty lines).
        assert_eq!(
            note(
                "Quote of the day\nLine one\n\nLine two",
                Some("From a friend")
            ),
            Some("From a friend\n\nQuote of the day\n\nLine one\n\n&nbsp;\n\nLine two\n".into())
        );
    }

    #[test]
    fn hosts() {
        assert_eq!(url_host("https://example.com"), Some("example.com".into()));
        assert_eq!(url_host("https://example.com/x y"), None);
        assert_eq!(url_host("example.com"), None);
        assert_eq!(url_host("https://"), None);
        assert_eq!(url_host("https:///path"), None);
        assert_eq!(url_host("https://www.a.b#frag"), Some("a.b".into()));
    }
}
