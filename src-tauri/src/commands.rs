//! Commands the UI calls (via `invoke`). They're all `async` so they run on
//! background threads, never on the UI thread.

use std::path::PathBuf;

use notter_core::{NoteDoc, NoteMeta, SearchHit};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::settings::Settings;
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: String,
    version: String,
    platform: &'static str,
    /// Desktop apps let the user choose the notes folder; Android uses app storage.
    can_choose_folder: bool,
}

pub fn app_info_of(app: &AppHandle) -> AppInfo {
    let pkg = app.package_info();
    AppInfo {
        name: pkg.name.clone(),
        version: pkg.version.to_string(),
        platform: std::env::consts::OS,
        can_choose_folder: cfg!(desktop),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    notes: Vec<NoteMeta>,
    folders: Vec<String>,
    /// Folder icon colours (kept with the notes and synced, see
    /// notter_core::folder_colors).
    folder_colors: notter_core::folder_colors::FolderColors,
    /// Folders whose notes aren't listed in All Notes (notter_core::hidden_folders).
    hidden_folders: notter_core::hidden_folders::HiddenFolders,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    info: AppInfo,
    settings: Settings,
    /// Suggested notes folder for first-run setup (desktop).
    default_folder: String,
    /// `None` until a notes folder is chosen.
    library: Option<Snapshot>,
}

fn snapshot(state: &AppState) -> CmdResult<Snapshot> {
    let lib = state.library()?;
    let lib = lib.lock().map_err(err)?;
    Ok(Snapshot {
        notes: lib.list(),
        folders: lib.folders(),
        folder_colors: lib.folder_colors(),
        hidden_folders: lib.hidden_folders(),
    })
}

/// The suggested place for notes: Documents/<App name>.
pub fn default_notes_folder(app: &AppHandle) -> PathBuf {
    if cfg!(mobile) {
        return app.path().app_data_dir().unwrap_or_default().join("notes");
    }
    let base = app
        .path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join(&app.package_info().name)
}

/// Everything the UI needs to draw its first screen, in one call.
#[tauri::command]
pub async fn bootstrap(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Bootstrap> {
    let library = if state.has_library() {
        Some(snapshot(&state)?)
    } else {
        None
    };
    Ok(Bootstrap {
        info: app_info_of(&app),
        settings: state.settings(),
        default_folder: default_notes_folder(&app).to_string_lossy().into_owned(),
        library,
    })
}

/// Shows the window once the UI has drawn (avoids a blank flash at startup).
/// Returns how long start-up took, in milliseconds.
#[tauri::command]
pub async fn frontend_ready(app: AppHandle, window: tauri::WebviewWindow) -> CmdResult<u64> {
    let elapsed = crate::STARTED
        .get()
        .map(|t| t.elapsed().as_millis() as u64)
        .unwrap_or(0);
    // A note in its own window: it waited hidden until its page drew.
    #[cfg(desktop)]
    if window.label() != "main" {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(elapsed);
    }
    let _ = window;
    log::info!("ready {elapsed} ms after start");
    // Started at sign-in: the window waits in the tray until it's opened.
    #[cfg(desktop)]
    if let Some(w) = app.get_webview_window("main")
        && !w.is_visible().unwrap_or(true)
        && !crate::background::starts_hidden(&app)
    {
        w.show().map_err(err)?;
        let _ = w.set_focus();
    }
    let _ = app;
    Ok(elapsed)
}

// ---- choosing files and folders ---------------------------------------------------
//
// Paths never come from the page: Rust shows the system's file or folder picker
// and uses what the user picked there. A page that was tricked into running
// someone else's script can then at most open a picker, not name a folder.

/// Desktop: the system's folder picker, attached to `window`. `None` if cancelled.
#[cfg(desktop)]
pub(crate) async fn ask_folder(
    window: &tauri::WebviewWindow,
    title: &str,
    start: Option<PathBuf>,
) -> CmdResult<Option<PathBuf>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let dialog = window.dialog().file().set_title(title);
        // Attached to the window (as the page's own dialogs were) where that works.
        #[cfg(any(windows, target_os = "macos"))]
        let dialog = dialog.set_parent(window);
        let mut dialog = dialog;
        if let Some(dir) = start.filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog.pick_folder(move |p| {
            let _ = tx.send(p);
        });
    }
    let picked = rx.await.map_err(err)?;
    picked.map(|p| p.into_path().map_err(err)).transpose()
}

/// Desktop: the system's save dialog for a file named `file_name`. `None` if cancelled.
#[cfg(desktop)]
async fn ask_save(
    window: &tauri::WebviewWindow,
    file_name: &str,
    kind: &str,
    ext: &str,
) -> CmdResult<Option<PathBuf>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let dialog = window
            .dialog()
            .file()
            .set_file_name(file_name)
            .add_filter(kind, &[ext]);
        #[cfg(any(windows, target_os = "macos"))]
        let dialog = dialog.set_parent(window);
        dialog.save_file(move |p| {
            let _ = tx.send(p);
        });
    }
    let picked = rx.await.map_err(err)?;
    picked.map(|p| p.into_path().map_err(err)).transpose()
}

/// "Change…" (Settings, first start): the user chooses the notes folder in
/// the system's folder picker. Remembered for `set_notes_folder`, and
/// returned so the page can show it; `None` if cancelled.
#[tauri::command]
pub async fn pick_notes_folder(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Option<String>> {
    #[cfg(desktop)]
    {
        let start = state
            .settings()
            .notes_folder
            .map(PathBuf::from)
            .unwrap_or_else(|| default_notes_folder(&app));
        // The suggested folder may not exist yet: start in its parent then.
        let start = if start.is_dir() {
            start
        } else {
            start.parent().map(PathBuf::from).unwrap_or(start)
        };
        let picked = ask_folder(&window, "Choose the Notes Folder", Some(start)).await?;
        *state.picked_folder.lock().map_err(err)? = picked.clone();
        Ok(picked.map(|p| p.to_string_lossy().into_owned()))
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, window, state);
        Err("The notes folder can't be changed on this device.".into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderOpened {
    #[serde(flatten)]
    snapshot: Snapshot,
    notes_folder: String,
    /// Pictures in it show only after a restart (it was open before in this
    /// session; see `AppState::allow_pictures`).
    pictures_after_restart: bool,
}

/// Opens the notes folder the user just picked (`pick_notes_folder`), or, when
/// no notes folder is open yet and none was picked (first start, Android), the
/// suggested one.
#[tauri::command]
pub async fn set_notes_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<FolderOpened> {
    let picked = state.picked_folder.lock().map_err(err)?.take();
    let folder = match picked {
        Some(p) => p,
        None if !state.has_library() => crate::notes_place::folder_when_none_open(&app, &state)?,
        None => return Err("Please choose a folder.".into()),
    };
    let pictures = state.open_library(&app, &folder)?;
    let notes_folder = folder.to_string_lossy().into_owned();
    let mut s = state.settings();
    s.notes_folder = Some(notes_folder.clone());
    state.set_settings(s)?;
    Ok(FolderOpened {
        snapshot: snapshot(&state)?,
        notes_folder,
        pictures_after_restart: !pictures,
    })
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: serde_json::Value,
) -> CmdResult<Settings> {
    let before = state.settings();
    let mut next = before.merged(patch)?;
    // Sync and the notes folder change only through their own commands (which
    // ask for the password again, or let the user pick the folder).
    next.sync = before.sync.clone();
    next.notes_folder = before.notes_folder.clone();
    state.set_settings(next.clone())?;
    // The tray icon and the sign-in entry follow the settings right away.
    #[cfg(desktop)]
    if (before.keep_running, before.open_at_login) != (next.keep_running, next.open_at_login) {
        crate::background::apply(&app, before.open_at_login != next.open_at_login);
    }
    if (
        before.reminder_notifications,
        before.countdown_notifications,
    ) != (next.reminder_notifications, next.countdown_notifications)
    {
        state.reminders.kick();
    }
    let _ = app;
    Ok(next)
}

#[tauri::command]
pub async fn list_notes(state: State<'_, AppState>) -> CmdResult<Snapshot> {
    snapshot(&state)
}

/// Runs `f` with the library locked, for changes: also schedules a sync.
pub(crate) fn mutate<T>(
    state: &AppState,
    f: impl FnOnce(&mut notter_core::Library) -> notter_core::Result<T>,
) -> CmdResult<T> {
    let out = with_lib(state, f)?;
    state.sync.edited();
    state.smart.kick();
    Ok(out)
}

/// Runs `f` with the library locked.
pub(crate) fn with_lib<T>(
    state: &AppState,
    f: impl FnOnce(&mut notter_core::Library) -> notter_core::Result<T>,
) -> CmdResult<T> {
    let lib = state.library()?;
    let mut lib = lib.lock().map_err(err)?;
    f(&mut lib).map_err(err)
}

#[tauri::command]
pub async fn read_note(state: State<'_, AppState>, id: String) -> CmdResult<NoteDoc> {
    with_lib(&state, |l| l.read(&id))
}

/// Autosave of a plain note. `locked`: the lock state the editor loaded the
/// note in (`false`). If the note was locked meanwhile (on another device),
/// the text is saved as a new locked note instead of being refused (or ever
/// written over the locked one): see `lock::save_as_locked_copy`.
#[tauri::command]
pub async fn save_note(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    body: String,
    locked: Option<bool>,
) -> CmdResult<NoteMeta> {
    let locked_now = with_lib(&state, |l| Ok(l.get(&id).is_some_and(|m| m.locked)))?;
    if locked_now && locked == Some(false) {
        return crate::lock::save_as_locked_copy(app, id, body).await;
    }
    mutate(&state, |l| l.save_body(&id, &body))
}

#[tauri::command]
pub async fn create_note(
    state: State<'_, AppState>,
    folder: String,
    body: Option<String>,
) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.create(&folder, body.as_deref().unwrap_or("")))
}

#[tauri::command]
pub async fn duplicate_note(state: State<'_, AppState>, id: String) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.duplicate(&id))
}

/// Progress of a big scan (the UI also gets `scan-progress` events).
#[tauri::command]
pub async fn scan_progress(state: State<'_, AppState>) -> CmdResult<crate::state::ScanProgress> {
    Ok(state.progress())
}

#[tauri::command]
pub async fn set_pinned(
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.set_pinned(&id, pinned))
}

/// The To-dos list: the open to-dos of every note (notter_core::todos).
#[tauri::command]
pub async fn list_todos(state: State<'_, AppState>) -> CmdResult<Vec<notter_core::todos::Todo>> {
    // Each note's to-dos are kept until it changes (this is asked for after every change).
    static CACHE: std::sync::Mutex<Option<notter_core::todos::TodoCache>> =
        std::sync::Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(Default::default);
    with_lib(&state, |l| l.todos_cached(cache))
}

/// Ticks a to-do from the To-dos list: `[x]`, or a repeating reminder's next
/// time. None when that line changed in the meantime (nothing saved).
#[tauri::command]
pub async fn tick_todo(
    state: State<'_, AppState>,
    id: String,
    line: usize,
    text: String,
) -> CmdResult<Option<NoteMeta>> {
    mutate(&state, |l| {
        l.tick_todo(&id, line, &text, chrono::Local::now().naive_local())
    })
}

#[tauri::command]
pub async fn set_note_math(
    state: State<'_, AppState>,
    id: String,
    math: Option<bool>,
) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.set_math(&id, math))
}

#[tauri::command]
pub async fn move_note(
    state: State<'_, AppState>,
    id: String,
    folder: String,
) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.move_note(&id, &folder))
}

#[tauri::command]
pub async fn trash_note(state: State<'_, AppState>, id: String) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.trash(&id))
}

#[tauri::command]
pub async fn restore_note(state: State<'_, AppState>, id: String) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.restore(&id))
}

#[tauri::command]
pub async fn purge_note(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    mutate(&state, |l| l.purge(&id))
}

#[tauri::command]
pub async fn empty_trash(state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    mutate(&state, |l| l.empty_trash())
}

#[tauri::command]
pub async fn create_folder(
    state: State<'_, AppState>,
    parent: String,
    name: String,
) -> CmdResult<Snapshot> {
    mutate(&state, |l| l.create_folder(&parent, &name))?;
    snapshot(&state)
}

#[tauri::command]
pub async fn rename_folder(
    state: State<'_, AppState>,
    path: String,
    name: String,
) -> CmdResult<Snapshot> {
    mutate(&state, |l| l.rename_folder(&path, &name))?;
    snapshot(&state)
}

#[tauri::command]
pub async fn move_folder(
    state: State<'_, AppState>,
    path: String,
    parent: String,
) -> CmdResult<Snapshot> {
    mutate(&state, |l| l.move_folder(&path, &parent))?;
    snapshot(&state)
}

/// Sets a folder's icon colour (`#rrggbb`), or back to the normal colour (`None`).
/// Hides a folder's notes (and its subfolders') from All Notes, or shows them again.
#[tauri::command]
pub async fn set_folder_hidden(
    state: State<'_, AppState>,
    path: String,
    hidden: bool,
) -> CmdResult<Snapshot> {
    mutate(&state, |l| l.set_folder_hidden(&path, hidden))?;
    snapshot(&state)
}

#[tauri::command]
pub async fn set_folder_color(
    state: State<'_, AppState>,
    path: String,
    color: Option<String>,
) -> CmdResult<Snapshot> {
    mutate(&state, |l| l.set_folder_color(&path, color.as_deref()))?;
    snapshot(&state)
}

#[tauri::command]
pub async fn delete_folder(state: State<'_, AppState>, path: String) -> CmdResult<Snapshot> {
    mutate(&state, |l| l.delete_folder(&path))?;
    snapshot(&state)
}

#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> CmdResult<Vec<SearchHit>> {
    with_lib(&state, |l| l.search(&query))
}

/// What a `save_attachment` call carries.
#[derive(Debug, PartialEq)]
struct Upload<'a> {
    note_id: String,
    ext: String,
    bytes: std::borrow::Cow<'a, [u8]>,
}

/// Reads a `save_attachment` call. Desktop sends the raw bytes as the request
/// body (fast) with `x-note-id` and `x-ext` headers. Android's webview can't
/// send raw bytes to the app, so there the call arrives as JSON: Notter sends
/// `{ noteId, ext, data }` with `data` in base64; a byte array sent as it is
/// arrives as an array of numbers (or an object with numbered keys), with
/// the id and extension in the headers.
fn upload_of<'a>(
    body: &'a tauri::ipc::InvokeBody,
    header: impl Fn(&str) -> Option<String>,
) -> CmdResult<Upload<'a>> {
    use base64::Engine;
    use serde_json::Value;
    let need = |v: Option<String>, what: &str| {
        v.filter(|s| !s.is_empty())
            .ok_or_else(|| format!("missing {what}"))
    };
    let bad = || "The file couldn't be read (its data was damaged on the way).".to_string();
    match body {
        tauri::ipc::InvokeBody::Raw(bytes) => Ok(Upload {
            note_id: need(header("x-note-id"), "x-note-id")?,
            ext: need(header("x-ext"), "x-ext")?,
            bytes: std::borrow::Cow::Borrowed(bytes),
        }),
        tauri::ipc::InvokeBody::Json(v) => {
            let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
            let note_id = need(field("noteId").or_else(|| header("x-note-id")), "note id")?;
            let ext = need(field("ext").or_else(|| header("x-ext")), "file type")?;
            let data = v.get("data").unwrap_or(v);
            let byte = |n: &Value| n.as_u64().filter(|n| *n <= 255).map(|n| n as u8);
            let bytes = match data {
                Value::String(s) => base64::engine::general_purpose::STANDARD
                    .decode(s.as_bytes())
                    .map_err(|_| bad())?,
                Value::Array(a) => a
                    .iter()
                    .map(byte)
                    .collect::<Option<Vec<u8>>>()
                    .ok_or_else(bad)?,
                Value::Object(m) if !m.contains_key("noteId") => {
                    let mut out = vec![0u8; m.len()];
                    for (k, n) in m {
                        let i: usize = k.parse().map_err(|_| bad())?;
                        *out.get_mut(i).ok_or_else(bad)? = byte(n).ok_or_else(bad)?;
                    }
                    out
                }
                _ => return Err("expected the file's bytes".into()),
            };
            Ok(Upload {
                note_id,
                ext,
                bytes: std::borrow::Cow::Owned(bytes),
            })
        }
    }
}

/// Saves a pasted/dropped image or an attached file (see [`upload_of`] for
/// how it arrives). For a locked note it is stored encrypted.
#[tauri::command]
pub async fn save_attachment(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<String> {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let up = upload_of(request.body(), header)?;
    mutate(&state, |l| {
        l.save_attachment(&up.note_id, &up.bytes, &up.ext)
    })
}

/// Opens the notes folder (or a note's file) in the system file manager.
#[tauri::command]
pub async fn show_notes_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let lib = state.library()?;
    let (root, file) = {
        let lib = lib.lock().map_err(err)?;
        let file = id.and_then(|id| lib.get(&id).map(|m| lib.abs(&m.path)));
        (lib.root().to_path_buf(), file)
    };
    match file {
        Some(f) => app.opener().reveal_item_in_dir(f).map_err(err),
        None => app
            .opener()
            .open_path(root.to_string_lossy(), None::<&str>)
            .map_err(err),
    }
}

#[derive(Clone, Serialize)]
struct ZipProgress {
    done: usize,
    total: usize,
}

/// Reports how far a zip is as `backup-progress` events (a few a second).
fn zip_progress(app: &AppHandle) -> impl FnMut(usize, usize) + Send + 'static {
    use tauri::Emitter;
    let app = app.clone();
    let mut last: Option<std::time::Instant> = None;
    move |done, total| {
        if done == total || last.is_none_or(|t| t.elapsed().as_millis() >= 150) {
            last = Some(std::time::Instant::now());
            let _ = app.emit("backup-progress", ZipProgress { done, total });
        }
    }
}

/// Writes a zip of the notes folder (or, with `folder`, of one folder in it,
/// e.g. "Work/Projects") on a background thread.
async fn write_zip(
    app: &AppHandle,
    state: &AppState,
    folder: Option<String>,
    dest: PathBuf,
) -> CmdResult<notter_core::archive::ZipSummary> {
    let root = state.library()?.lock().map_err(err)?.root().to_path_buf();
    let progress = zip_progress(app);
    tauri::async_runtime::spawn_blocking(move || {
        notter_core::archive::write_zip(&root, folder.as_deref(), &dest, progress)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

/// "Back Up All Notes…" (no `folder`) and "Export Folder as Zip…" (desktop):
/// asks where to save the .zip (suggesting `name`.zip), then writes it.
/// `None` if the user cancelled.
#[tauri::command]
pub async fn export_zip(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    name: String,
    folder: Option<String>,
) -> CmdResult<Option<notter_core::archive::ZipSummary>> {
    #[cfg(desktop)]
    {
        let name = notter_core::names::safe_name(&name);
        let Some(dest) = ask_save(&window, &format!("{name}.zip"), "Zip", "zip").await? else {
            return Ok(None);
        };
        write_zip(&app, &state, folder, dest).await.map(Some)
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, window, state, name, folder);
        Err("Use Share on this device.".into())
    }
}

/// "Import Folder…" (desktop): asks for a folder, then copies its Markdown
/// files (and pictures) into the notes folder. Returns the number of notes,
/// or `None` if the user cancelled.
#[tauri::command]
pub async fn import_folder(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Option<usize>> {
    #[cfg(desktop)]
    {
        let Some(src) = ask_folder(&window, "Import a Folder of Notes", None).await? else {
            return Ok(None);
        };
        mutate(&state, |l| notter_core::archive::import_folder(l, &src)).map(Some)
    }
    #[cfg(not(desktop))]
    {
        let _ = (window, state);
        Err("Only available on computers".into())
    }
}

/// A note in its own window opens Settings in the main window (note windows
/// can't change settings themselves). `tab`: the Settings page to show.
#[tauri::command]
pub async fn open_settings(app: AppHandle, tab: Option<String>) -> CmdResult<()> {
    use tauri::Emitter;
    #[cfg(desktop)]
    crate::background::show_main(&app);
    app.emit("open-settings", tab).map_err(err)
}

/// Is this the development flavour ("… Dev")? It never updates itself.
fn is_dev_flavour(app: &AppHandle) -> bool {
    app.config().identifier.ends_with(".dev")
}

/// Where releases are published (`latest.json` is the updater's list).
#[cfg_attr(desktop, allow(dead_code))] // phones only (and tests)
const RELEASES: &str = "https://github.com/DhairyaVyas/notter/releases/latest/download";

/// Phones: the newest released version, from the same `latest.json` the
/// computers' updater reads.
#[cfg(mobile)]
async fn latest_version() -> Result<String, String> {
    let text = notter_core::sync::http_get_text(RELEASES, "latest.json")
        .await
        .map_err(|e| format!("Couldn't check for updates: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "Couldn't check for updates.".to_string())?;
    v.get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .filter(|s| version_parts(s).is_some())
        .ok_or_else(|| "Couldn't check for updates.".to_string())
}

/// "0.6.1" -> [0, 6, 1]; anything else (letters, empty parts) -> None.
#[cfg_attr(desktop, allow(dead_code))] // phones only (and tests)
fn version_parts(v: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = v.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty() && p.len() <= 4)
}

/// Is `latest` a newer version than `current`? ("0.10.0" > "0.9.2")
#[cfg_attr(desktop, allow(dead_code))] // phones only (and tests)
fn is_newer(latest: &str, current: &str) -> bool {
    match (version_parts(latest), version_parts(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

/// Checks GitHub Releases for a newer version. Computers install it and
/// restart; phones tell the UI (event "update-available"), which offers the
/// download page.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> CmdResult<String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_updater::UpdaterExt;
        if is_dev_flavour(&app) {
            return Ok("The development version doesn't update itself.".into());
        }
        let update = app
            .updater()
            .map_err(err)?
            .check()
            .await
            .map_err(|e| format!("Couldn't check for updates: {e}"))?;
        match update {
            Some(u) => {
                u.download_and_install(|_, _| {}, || {})
                    .await
                    .map_err(|e| format!("Couldn't install the update: {e}"))?;
                crate::background::before_restart(&app);
                app.restart();
            }
            None => Ok("You have the latest version.".into()),
        }
    }
    #[cfg(mobile)]
    {
        use tauri::Emitter;
        let latest = latest_version().await?;
        let current = app.package_info().version.to_string();
        if is_newer(&latest, &current) {
            let _ = app.emit("update-available", latest.clone());
            Ok(format!("Notter {latest} is available."))
        } else {
            Ok("You have the latest version.".into())
        }
    }
}

/// Quietly checks for an update a little after startup and tells the UI
/// (event "update-available" with the new version), which offers it.
pub fn spawn_update_check(app: AppHandle) {
    if is_dev_flavour(&app) || cfg!(debug_assertions) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        use tauri::Emitter;
        tokio_sleep(std::time::Duration::from_secs(8)).await;
        #[cfg(desktop)]
        {
            use tauri_plugin_updater::UpdaterExt;
            if let Ok(updater) = app.updater() {
                if let Ok(Some(u)) = updater.check().await {
                    let _ = app.emit("update-available", u.version.clone());
                }
            }
        }
        #[cfg(mobile)]
        if let Ok(latest) = latest_version().await {
            if is_newer(&latest, &app.package_info().version.to_string()) {
                let _ = app.emit("update-available", latest);
            }
        }
    });
}

async fn tokio_sleep(d: std::time::Duration) {
    let (tx, rx) = tauri::async_runtime::channel::<()>(1);
    std::thread::spawn(move || {
        std::thread::sleep(d);
        let _ = tx.blocking_send(());
    });
    let mut rx = rx;
    let _ = rx.recv().await;
}

/// Evaluates the math lines of a note (lines ending in "="). Runs off the UI thread.
#[tauri::command]
pub async fn math_eval(
    app: AppHandle,
    lines: Vec<String>,
) -> CmdResult<Vec<notter_core::math::LineResult>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let use_currency = state.settings().currency_enabled;
        let engine = state.math.read().map_err(err)?;
        if use_currency {
            Ok(engine.evaluate(&lines))
        } else {
            let mut plain = engine.clone();
            plain.set_exchange_rates(None);
            Ok(plain.evaluate(&lines))
        }
    })
    .await
    .map_err(err)?
}

/// The title of the web page at `url`, for a link pasted into a note, or None
/// (no title, not a public web page, or no answer within 5 seconds). Google
/// Maps links give "📍 <place>". See notter_core::linktitle.
#[tauri::command]
pub async fn link_title(url: String) -> Option<String> {
    notter_core::linktitle::link_title(&url).await
}

/// Android: writes the .zip (all notes, or one `folder`) into the app's cache
/// and opens the share sheet. `name` is the file name without ".zip".
#[tauri::command]
pub async fn export_zip_share(
    app: AppHandle,
    state: State<'_, AppState>,
    folder: Option<String>,
    name: Option<String>,
) -> CmdResult<notter_core::archive::ZipSummary> {
    // One zip at a time in the cache (the last one shared is removed now).
    let dir = app.path().app_cache_dir().map_err(err)?.join("backup");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let name = name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("{} backup {}", app.package_info().name, chrono_date()));
    let path = dir.join(format!("{}.zip", notter_core::names::safe_name(&name)));
    let summary = write_zip(&app, &state, folder, path.clone()).await?;
    #[cfg(target_os = "android")]
    {
        let handle = app
            .state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone();
        let args = serde_json::json!({ "path": path.to_string_lossy(), "mime": "application/zip", "title": name });
        tauri::async_runtime::spawn_blocking(move || {
            handle.run_mobile_plugin::<()>("shareFile", args)
        })
        .await
        .map_err(err)?
        .map_err(err)?;
    }
    #[cfg(not(target_os = "android"))]
    let _ = path;
    Ok(summary)
}

/// Saves one note as a file (Markdown, text or HTML made by the UI). Desktop:
/// asks where to save it. Android: opens the share sheet instead.
/// Returns false if the user cancelled.
#[tauri::command]
pub async fn export_note(
    app: AppHandle,
    name: String,
    ext: String,
    contents: String,
) -> CmdResult<bool> {
    let ext = match ext.as_str() {
        "md" | "txt" | "html" => ext,
        _ => return Err("Unsupported format".into()),
    };
    let base = notter_core::names::safe_name(&name);
    let file_name = format!("{base}.{ext}");
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::DialogExt;
        let label = match ext.as_str() {
            "md" => "Markdown",
            "txt" => "Text",
            _ => "Web page",
        };
        let dialog = app
            .dialog()
            .file()
            .set_file_name(&file_name)
            .add_filter(label, &[ext.as_str()]);
        let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file())
            .await
            .map_err(err)?;
        let Some(path) = picked else { return Ok(false) };
        let path = path.into_path().map_err(err)?;
        notter_core::library::atomic_write(&path, contents.as_bytes()).map_err(err)?;
        Ok(true)
    }
    #[cfg(target_os = "android")]
    {
        let dir = app.path().app_cache_dir().map_err(err)?.join("share");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(err)?;
        let path = dir.join(&file_name);
        std::fs::write(&path, contents.as_bytes()).map_err(err)?;
        let mime = match ext.as_str() {
            "md" => "text/markdown",
            "txt" => "text/plain",
            _ => "text/html",
        };
        let handle = app
            .state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone();
        let args =
            serde_json::json!({ "path": path.to_string_lossy(), "mime": mime, "title": base });
        tauri::async_runtime::spawn_blocking(move || {
            handle.run_mobile_plugin::<()>("shareFile", args)
        })
        .await
        .map_err(err)?
        .map_err(err)?;
        Ok(true)
    }
    #[cfg(not(any(desktop, target_os = "android")))]
    {
        let _ = (app, contents);
        Err("Not available on this device".into())
    }
}

/// The file a relative link in a note points to (e.g. `../_attachments/x.pdf`),
/// checked to be inside the notes folder. The link is checked as text before
/// anything is looked up, so nothing outside the folder is ever touched: on
/// Windows even looking at `\\server\share\x.pdf` sends the user's login to that server.
pub(crate) fn attachment_path(
    state: &AppState,
    id: &str,
    href: &str,
) -> CmdResult<std::path::PathBuf> {
    let (root, dir) = {
        let lib = state.library()?;
        let lib = lib.lock().map_err(err)?;
        let meta = lib.get(id).ok_or("Note not found")?;
        let abs = lib.abs(&meta.path);
        (
            lib.root().to_path_buf(),
            abs.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
        )
    };
    const OUTSIDE: &str = "Only files inside your notes folder can be opened.";
    let rel = percent_decode(href.split(['?', '#']).next().unwrap_or(""));
    let path = join_inside(&root, &dir, &rel).ok_or(OUTSIDE)?;
    let path = path
        .canonicalize()
        .map_err(|_| "That file isn't there any more.".to_string())?;
    let root = root.canonicalize().map_err(err)?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err(OUTSIDE.into());
    }
    Ok(path)
}

/// `rel` (parts separated by `/`) joined onto `dir`, or None if it isn't a plain
/// relative link that stays inside `root` (no drive, `\\`, `:` or NUL anywhere).
fn join_inside(
    root: &std::path::Path,
    dir: &std::path::Path,
    rel: &str,
) -> Option<std::path::PathBuf> {
    let mut path = dir.to_path_buf();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            p if p.contains(['\\', ':', '\0']) => return None,
            p => path.push(p),
        }
    }
    (path.starts_with(root) && path != root).then_some(path)
}

/// File types a click in a note opens in their app. Anything else (programs,
/// scripts, shortcuts…) is only shown in its folder: a link can read
/// "Invoice.pdf" while the file it points to is a program.
const OPENABLE: &[&str] = &[
    // documents
    "pdf", "txt", "md", "markdown", "rtf", "csv", "tsv", "doc", "docx", "xls", "xlsx", "ppt",
    "pptx", "odt", "ods", "odp", "pages", "numbers", "key", "epub", "ics", "vcf",
    // pictures (not .svg: it usually opens in a web browser, where script in it runs)
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif",
    // audio
    "mp3", "m4a", "wav", "ogg", "oga", "opus", "flac", "aac", "aif", "aiff", // video
    "mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv",
    // archives (they open as a folder)
    "zip",
];

fn openable(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| OPENABLE.contains(&e.to_ascii_lowercase().as_str()))
}

/// Files Windows Explorer reads just by showing them (shortcuts, folder and
/// library settings, themes): never opened or shown in their folder.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn shortcut_like(path: &std::path::Path) -> bool {
    const KINDS: &[&str] = &[
        "url",
        "lnk",
        "scf",
        "library-ms",
        "searchconnector-ms",
        "theme",
        "themepack",
        "desktopthemepack",
        "ini",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg_attr(target_os = "android", allow(dead_code))]
fn not_shown(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!(
        "For safety, Notter doesn't open or show shortcut files like \u{201c}{name}\u{201d}. If you trust it, find it in the notes folder's _attachments folder yourself."
    )
}

fn not_openable(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if cfg!(any(target_os = "android", target_os = "ios")) {
        format!(
            "For safety, Notter only opens documents, pictures, audio and video. \u{201c}{name}\u{201d} wasn't opened."
        )
    } else {
        format!(
            "For safety, Notter only opens documents, pictures, audio and video. \u{201c}{name}\u{201d} is shown in its folder instead."
        )
    }
}

/// Opens a file linked from a note (e.g. a PDF in _attachments) with the system's
/// default program. Only files inside the notes folder can be opened this way.
/// `name` is the name shown in the note (Android names the copy it hands over after it).
#[tauri::command]
pub async fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    href: String,
    name: Option<String>,
) -> CmdResult<()> {
    // A file of a locked note: decrypted into a private folder (emptied
    // when locked notes lock again), then opened like any other.
    if let Some(file) = crate::lock::open_locked_link(&app, &id, &href).await? {
        let shown = std::path::PathBuf::from(format!("attachment.{}", file.ext));
        let file_name = open_file_name(&shown, name.as_deref());
        if !openable(&shown) {
            return Err(format!(
                "For safety, Notter only opens documents, pictures, audio and video. \u{201c}{file_name}\u{201d} wasn't opened."
            ));
        }
        let copy = crate::lock::open_file_dir(&app)?.join(file_name);
        std::fs::write(&copy, &file.data).map_err(err)?;
        // Its key comes with the link, so it may have been made by anyone: Windows
        // treats it as downloaded (Office's Protected View), like synced files.
        notter_core::sync::motw::mark_from_internet(&copy);
        return open_path(&app, copy).await;
    }
    let path = attachment_path(&state, &id, &href)?;
    #[cfg(not(target_os = "android"))]
    if !openable(&path) {
        // Showing a shortcut-like file in Explorer makes Windows read it (its
        // icon may point at another computer, which leaks the Windows sign-in
        // hash): those aren't shown either.
        if shortcut_like(&path) {
            return Err(not_shown(&path));
        }
        use tauri_plugin_opener::OpenerExt;
        app.opener().reveal_item_in_dir(&path).map_err(err)?;
        return Err(not_openable(&path));
    }
    #[cfg(target_os = "android")]
    if !openable(&path) {
        return Err(not_openable(&path));
    }
    #[cfg(target_os = "android")]
    {
        // Other apps can't read Notter's private folder: give them a copy in the
        // cache, shared through the FileProvider, named like the chip.
        let dir = app.path().app_cache_dir().map_err(err)?.join("open");
        std::fs::create_dir_all(&dir).map_err(err)?;
        remove_old_files(&dir, std::time::Duration::from_secs(24 * 3600));
        let copy = dir.join(open_file_name(&path, name.as_deref()));
        std::fs::copy(&path, &copy).map_err(err)?;
        open_path(&app, copy).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = name;
        open_path(&app, path).await
    }
}

/// Opens a file with the app the system uses for its type (Android: through
/// the FileProvider, so the file must be in the app's cache).
async fn open_path(app: &AppHandle, path: std::path::PathBuf) -> CmdResult<()> {
    #[cfg(target_os = "android")]
    {
        let handle = app
            .state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone();
        let args = serde_json::json!({ "path": path.to_string_lossy() });
        tauri::async_runtime::spawn_blocking(move || {
            handle.run_mobile_plugin::<()>("openFile", args)
        })
        .await
        .map_err(err)?
        .map_err(err)
    }
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .map_err(err)
    }
}

/// A file name for a copy of `path` handed to another app: the name shown in
/// the note (made safe), always ending in the file's real extension.
fn open_file_name(path: &std::path::Path, name: Option<&str>) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let safe: String = name
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() && !r#"/\:*?"<>|"#.contains(*c))
        .collect();
    let safe = safe.trim().trim_start_matches('.').trim();
    let mut out = if safe.is_empty() {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into())
    } else {
        safe.chars().take(120).collect()
    };
    if !ext.is_empty()
        && !out
            .to_lowercase()
            .ends_with(&format!(".{}", ext.to_lowercase()))
    {
        out = format!("{out}.{ext}");
    }
    out
}

/// Deletes files in `dir` older than `age` (copies handed to other apps).
#[cfg(target_os = "android")]
fn remove_old_files(dir: &std::path::Path, age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d > age);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The bytes of a file linked from a note (e.g. a CSV for the viewer), sent as
/// raw binary rather than JSON, which would be slow for big files.
#[tauri::command]
pub async fn read_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    href: String,
) -> CmdResult<tauri::ipc::Response> {
    // A file of a locked note: decrypted in memory, never written out.
    if let Some(mut file) = crate::lock::open_locked_link(&app, &id, &href).await? {
        return Ok(tauri::ipc::Response::new(std::mem::take(&mut file.data)));
    }
    const MAX: u64 = 200 * 1024 * 1024;
    let path = attachment_path(&state, &id, &href)?;
    let size = std::fs::metadata(&path).map_err(err)?.len();
    if size > MAX {
        return Err(format!(
            "This file is too big to open in Notter ({} MB; the limit is 200 MB). Open it in another app instead.",
            size / (1024 * 1024)
        ));
    }
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(err)?
        .map_err(|e| format!("Couldn't read the file: {e}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

fn percent_decode(s: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn newer_versions() {
        assert!(super::is_newer("0.6.1", "0.6.0"));
        assert!(super::is_newer("0.10.0", "0.9.9"));
        assert!(super::is_newer("1.0", "0.99.99"));
        assert!(!super::is_newer("0.6.0", "0.6.0"));
        assert!(!super::is_newer("0.6", "0.6.0"));
        assert!(!super::is_newer("0.5.9", "0.6.0"));
        assert!(
            !super::is_newer("0.7.0-beta", "0.6.0"),
            "not a plain version"
        );
        assert!(!super::is_newer("", "0.6.0"));
        assert!(!super::is_newer("1..2", "0.6.0"));
    }

    #[test]
    fn names_for_opened_copies() {
        use std::path::Path;
        let p = Path::new("/n/_attachments/01jabc.pdf");
        assert_eq!(
            super::open_file_name(p, Some("Report Q3.pdf")),
            "Report Q3.pdf"
        );
        assert_eq!(super::open_file_name(p, Some("Report")), "Report.pdf");
        assert_eq!(super::open_file_name(p, Some("a/b:c?.PDF")), "abc.PDF");
        assert_eq!(super::open_file_name(p, Some("  ")), "01jabc.pdf");
        assert_eq!(super::open_file_name(p, None), "01jabc.pdf");
        assert_eq!(super::open_file_name(p, Some("..pdf")), "pdf.pdf");
    }

    #[test]
    fn uploads_arrive_raw_or_as_json() {
        use super::upload_of;
        use tauri::ipc::InvokeBody;
        let headers = |name: &str| match name {
            "x-note-id" => Some("01NOTE".to_string()),
            "x-ext" => Some("png".to_string()),
            _ => None,
        };
        let none = |_: &str| None;
        // Desktop: raw bytes plus headers.
        let raw = InvokeBody::Raw(vec![1, 2, 255]);
        let up = upload_of(&raw, headers).unwrap();
        assert_eq!((up.note_id.as_str(), up.ext.as_str()), ("01NOTE", "png"));
        assert_eq!(&*up.bytes, &[1, 2, 255]);
        assert!(upload_of(&raw, none).unwrap_err().contains("missing"));
        // Android: what Notter sends, base64 in JSON (no headers needed).
        let json =
            InvokeBody::Json(serde_json::json!({ "noteId": "01A", "ext": "jpg", "data": "AQL/" }));
        let up = upload_of(&json, none).unwrap();
        assert_eq!((up.note_id.as_str(), up.ext.as_str()), ("01A", "jpg"));
        assert_eq!(&*up.bytes, &[1, 2, 255]);
        // A byte array turned into JSON: numbers, or numbered keys, plus headers.
        let arr = InvokeBody::Json(serde_json::json!([1, 2, 255]));
        assert_eq!(&*upload_of(&arr, headers).unwrap().bytes, &[1, 2, 255]);
        let obj = InvokeBody::Json(serde_json::json!({ "0": 1, "2": 255, "1": 2 }));
        assert_eq!(&*upload_of(&obj, headers).unwrap().bytes, &[1, 2, 255]);
        // Damaged data is refused, not saved.
        for bad in [
            serde_json::json!({ "noteId": "01A", "ext": "png", "data": "%%%" }),
            serde_json::json!({ "noteId": "01A", "ext": "png", "data": [1, 256] }),
            serde_json::json!({ "noteId": "01A", "ext": "png", "data": { "0": 1, "5": 2 } }),
            serde_json::json!({ "noteId": "01A", "ext": "png", "data": true }),
        ] {
            assert!(
                upload_of(&InvokeBody::Json(bad.clone()), none).is_err(),
                "{bad}"
            );
        }
        assert!(upload_of(&arr, none).unwrap_err().contains("missing"));
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(super::percent_decode("My%20File.pdf"), "My File.pdf");
        assert_eq!(super::percent_decode("caf%C3%A9%2"), "café%2");
        assert_eq!(super::percent_decode("plain"), "plain");
    }

    #[test]
    fn links_stay_inside_the_notes_folder() {
        use std::path::{Path, PathBuf};
        let root = Path::new("/n");
        let dir = Path::new("/n/Work");
        let join = |rel: &str| super::join_inside(root, dir, rel);
        assert_eq!(
            join("../_attachments/a.pdf"),
            Some(PathBuf::from("/n/_attachments/a.pdf"))
        );
        assert_eq!(join("x.pdf"), Some(PathBuf::from("/n/Work/x.pdf")));
        assert_eq!(join("../../etc/passwd"), None);
        assert_eq!(join(".."), None);
        // Windows network shares, drives and hidden streams never get looked up.
        assert_eq!(join(r"\\evil.example\s\x.pdf"), None);
        assert_eq!(join("C:x.exe"), None);
        assert_eq!(join("a.pdf:stream"), None);
        assert_eq!(join("a\0.pdf"), None);
    }

    #[test]
    fn print_job_names() {
        use super::print_job_name;
        assert_eq!(print_job_name(Some("Shopping list")), "Shopping list");
        assert_eq!(
            print_job_name(Some("  Two\nlines\t here ")),
            "Two lines here"
        );
        assert_eq!(print_job_name(Some("\u{7}")), "Notter");
        assert_eq!(print_job_name(None), "Notter");
        assert_eq!(print_job_name(Some(&"é".repeat(200))).chars().count(), 80);
    }

    #[test]
    fn only_documents_and_media_open() {
        use std::path::Path;
        for ok in ["a.pdf", "b.JPG", "c.docx", "d.mp4", "e.zip", "f.csv"] {
            assert!(super::openable(Path::new(ok)), "{ok}");
        }
        for no in [
            "a.exe",
            "b.bat",
            "c.lnk",
            "d.url",
            "e.hta",
            "f.js",
            "g.vbs",
            "h.scr",
            "i.msi",
            "j.ps1",
            "k.cmd",
            "l.desktop",
            "m.app",
            "n.sh",
            "o.html",
            "p.docm",
            "q.svg",
            "noext",
        ] {
            assert!(!super::openable(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn shortcut_files_are_not_even_shown() {
        use std::path::Path;
        for no in [
            "a.url",
            "b.LNK",
            "x.library-ms",
            "y.searchConnector-ms",
            "desktop.ini",
            "t.theme",
            "s.scf",
        ] {
            assert!(super::shortcut_like(Path::new(no)), "{no}");
            assert!(!super::openable(Path::new(no)), "{no}");
        }
        for shown in ["a.exe", "b.zip", "c.html", "noext"] {
            assert!(!super::shortcut_like(Path::new(shown)), "{shown}");
        }
    }
}

/// Opens the system print dialog for the window (the UI shows only the note
/// or the folder while printing). "Save as PDF" lives in that dialog.
/// `title` (the note's or folder's) names the print job on Android, and so
/// the PDF it saves; computers take the page's title.
#[tauri::command]
pub async fn print_page(window: tauri::WebviewWindow, title: Option<String>) -> CmdResult<()> {
    // The window that asked: the main one, or a note in its own window.
    #[cfg(desktop)]
    {
        let _ = title;
        window.print().map_err(err)
    }
    // Returns once Android is done with the page (printed, saved or
    // cancelled): the page stays ready to print until then.
    #[cfg(target_os = "android")]
    {
        crate::mobile::print(window.app_handle(), &print_job_name(title.as_deref())).await
    }
    #[cfg(not(any(desktop, target_os = "android")))]
    {
        let _ = (window, title);
        Err("Printing isn't available on this device. Use Share instead.".into())
    }
}

/// The print job's name: the title on one line, without control characters,
/// at most 80 characters ("Notter" when there's none).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn print_job_name(title: Option<&str>) -> String {
    let one_line: String = title
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let name: String = one_line
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "Notter".into()
    } else {
        name.into()
    }
}

// ---- AI add-on ------------------------------------------------------------------

#[tauri::command]
pub async fn ai_status(app: AppHandle) -> CmdResult<crate::addons::AiStatus> {
    Ok(crate::addons::status(&app))
}

#[tauri::command]
pub async fn ai_install(app: AppHandle) -> CmdResult<crate::addons::AiStatus> {
    crate::addons::install(&app).await?;
    // Already connected to Claude? Keep it pointing at the new copy.
    let _ = crate::addons::connect_claude_desktop_if_connected(&app);
    Ok(crate::addons::status(&app))
}

#[tauri::command]
pub async fn ai_remove(app: AppHandle) -> CmdResult<crate::addons::AiStatus> {
    crate::addons::remove(&app)?;
    Ok(crate::addons::status(&app))
}

#[tauri::command]
pub async fn ai_connect_claude_desktop(
    app: AppHandle,
    connect: bool,
) -> CmdResult<crate::addons::AiStatus> {
    if connect {
        crate::addons::connect_claude_desktop(&app)?;
    } else {
        crate::addons::disconnect_claude_desktop()?;
    }
    Ok(crate::addons::status(&app))
}

/// Android: lets the user pick a folder (system picker) and imports its .md files.
#[tauri::command]
pub async fn import_folder_android(app: AppHandle, state: State<'_, AppState>) -> CmdResult<usize> {
    #[cfg(target_os = "android")]
    {
        #[derive(serde::Deserialize)]
        struct Picked {
            #[allow(dead_code)]
            count: usize,
        }
        let staging = app
            .path()
            .app_cache_dir()
            .map_err(err)?
            .join(format!("import-{}", chrono_date()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(err)?;
        let handle = app
            .state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone();
        let args = serde_json::json!({ "dest": staging.to_string_lossy() });
        let picked: Result<Picked, _> = tauri::async_runtime::spawn_blocking(move || {
            handle.run_mobile_plugin::<Picked>("importFolder", args)
        })
        .await
        .map_err(err)?;
        let result = match picked {
            Ok(_) => mutate(&state, |l| notter_core::archive::import_folder(l, &staging)),
            Err(e) if e.to_string().contains("cancelled") => Ok(0),
            Err(e) => Err(e.to_string()),
        };
        let _ = std::fs::remove_dir_all(&staging);
        result
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, state);
        Err("Only available on Android".into())
    }
}

fn chrono_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    notter_core::note::format_time(secs * 1000)[..10].to_string()
}

// ---- sync -------------------------------------------------------------------------

#[tauri::command]
pub async fn sync_status(state: State<'_, AppState>) -> CmdResult<crate::sync::SyncStatus> {
    Ok(state.sync.status())
}

/// Starts a sync right away (returns immediately).
#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>) -> CmdResult<()> {
    state.sync.kick();
    Ok(())
}

/// Runs a sync and waits for it (used when the app goes to the background or closes).
#[tauri::command]
pub async fn sync_flush(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let sync = state.sync.clone();
    let run = sync.run_once(&app);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(8), run).await;
    Ok(())
}

#[derive(serde::Serialize)]
pub struct SecretsSaved {
    secret: bool,
    passphrase: bool,
}

#[tauri::command]
pub async fn sync_secrets_saved(app: AppHandle) -> CmdResult<SecretsSaved> {
    let s = crate::sync::secrets_of(&app);
    Ok(SecretsSaved {
        secret: s.get(crate::sync::SECRET_KEY).is_some(),
        passphrase: s.get(crate::sync::PASSPHRASE_KEY).is_some(),
    })
}

/// "Test Connection": tries the storage with the values typed in Settings
/// (falling back to the saved password / passphrase when left empty).
#[tauri::command]
pub async fn sync_test(
    app: AppHandle,
    state: State<'_, AppState>,
    config: crate::settings::SyncSettings,
    secret: Option<String>,
    passphrase: Option<String>,
    device_name: Option<String>,
) -> CmdResult<String> {
    let saved = crate::sync::secrets_of(&app);
    // The saved password only for the saved server: never sent to a new address.
    let same = crate::sync::same_server(&config, &state.settings().sync);
    let secret = secret
        .filter(|s| !s.is_empty())
        .or_else(|| same.then(|| saved.get(crate::sync::SECRET_KEY)).flatten());
    let passphrase = passphrase
        .filter(|s| !s.is_empty())
        .or_else(|| saved.get(crate::sync::PASSPHRASE_KEY));
    let name = device_name.unwrap_or_else(|| state.settings().device_name);
    let Some(cfg) = crate::sync::build_config(&config, &name, secret, passphrase)? else {
        return Ok("Sync is off.".into());
    };
    let probe_dir = state.data_dir.join("sync-test");
    let engine = notter_core::sync::SyncEngine::new(cfg, probe_dir.clone()).map_err(err)?;
    let result = engine.test_connection().await;
    let _ = std::fs::remove_dir_all(&probe_dir);
    result.map_err(err)?;
    Ok("Connected. Your storage is ready to sync.".into())
}

/// "Save & Sync" in Settings.
#[tauri::command]
pub async fn sync_configure(
    app: AppHandle,
    config: crate::settings::SyncSettings,
    secret: Option<String>,
    passphrase: Option<String>,
    device_name: Option<String>,
) -> CmdResult<Settings> {
    crate::sync::check_new_passphrase(&app, &config, secret.clone(), passphrase.clone()).await?;
    crate::sync::save_settings(&app, config, secret, passphrase, device_name)
}
