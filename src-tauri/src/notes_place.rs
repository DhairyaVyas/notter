//! Android: where the notes are kept (Settings → General → Notes folder).
//!
//! * Inside Notter (the default): the app's own storage. Only Notter can see
//!   the notes there, and Android's phone backup takes them along (see
//!   res/xml/data_extraction_rules.xml).
//! * A visible folder, Documents/Notter: file managers and other apps (Markor,
//!   Obsidian, …) can open and edit the notes. That needs Android's "All files
//!   access" for Notter (Android 11 and newer). Locked notes stay encrypted.
//!   Any app may add files there (Android lets it). A `.nomedia` file keeps
//!   the notes' pictures out of Gallery and away from apps that may only see
//!   the phone's photos and media.
//!
//! Moving the notes never puts them at risk: everything is copied into a
//! hidden folder next to the new place and compared with the original, byte
//! for byte; only then does that folder get its name and the settings switch
//! to it. Until that moment the old folder stays in use, so a move cut short
//! (Notter stopped, the phone switched off) leaves the notes where they were.
//! Only after the switch is the old copy removed. The version history and
//! sync's record of what was synced come along (they're kept per folder in
//! the app's data); the search index is built for the new place before the
//! switch, so the list is complete right away.
//!
//! If "All files access" is taken away later, Notter doesn't open the visible
//! folder (it would see only some notes, and sync would take the others as
//! deleted): the first screen says so, and offers to allow it again or to move
//! the notes back inside Notter.
//!
//! Computers choose their notes folder in their own way (`pick_notes_folder`).

// Moving and checking are used on Android only (and tested everywhere).
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::settings::Settings;
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// What `notes_place` says.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesPlace {
    /// Android 11 or newer: the notes can be kept in a visible folder.
    pub supported: bool,
    /// The notes are inside Notter (else in `folder`, a visible folder).
    pub inside: bool,
    /// Where the notes are.
    pub folder: String,
    /// Where "Move to a Visible Folder…" puts them.
    pub visible_folder: String,
    /// Notter has Android's "All files access".
    pub access: bool,
    /// Why the visible folder isn't open: "access" (no "All files access")
    /// or "missing" (the folder isn't there any more).
    pub problem: Option<&'static str>,
}

/// Where the notes are and whether they can move (Android; elsewhere `supported` is false).
#[tauri::command]
pub async fn notes_place(app: AppHandle, state: State<'_, AppState>) -> CmdResult<NotesPlace> {
    #[cfg(target_os = "android")]
    return android::place(&app, &state).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(NotesPlace {
            inside: false,
            folder: state.settings().notes_folder.unwrap_or_default(),
            ..Default::default()
        })
    }
}

/// Android: opens Android's "All files access" screen for Notter. True once
/// it's allowed (when the user comes back).
#[tauri::command]
pub async fn notes_place_access(app: AppHandle) -> CmdResult<bool> {
    #[cfg(target_os = "android")]
    return android::request_access(&app).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("Only on Android.".into())
    }
}

/// Android: moves the notes to the visible folder (`visible`) or back inside
/// Notter. Returns where they are now.
#[tauri::command]
pub async fn notes_place_move(
    app: AppHandle,
    state: State<'_, AppState>,
    visible: bool,
) -> CmdResult<String> {
    #[cfg(target_os = "android")]
    return android::move_notes(&app, &state, visible).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, state, visible);
        Err("Only on Android.".into())
    }
}

/// The notes folder to open at start (None: none now). Computers: the one
/// chosen. Android: inside Notter, or the visible folder when Notter can read
/// all of it.
pub fn startup_folder(app: &AppHandle, state: &AppState) -> Option<PathBuf> {
    let settings = state.settings();
    #[cfg(target_os = "android")]
    {
        let inside = crate::commands::default_notes_folder(app);
        let access = android::all_files_access();
        match problem(&settings, access, |p| p.is_dir()) {
            Some(why) => {
                log::warn!("not opening the notes folder ({why}): see Settings");
                None
            }
            None => Some(match visible_folder(&settings) {
                Some(visible) => {
                    keep_media_private(&visible);
                    visible
                }
                None => inside,
            }),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        if cfg!(mobile) {
            Some(crate::commands::default_notes_folder(app))
        } else {
            settings.notes_folder.map(PathBuf::from)
        }
    }
}

/// The notes folder the background sync works on (background_sync.rs, while
/// Notter is closed): inside Notter (`<data_dir>/notes`, as the app has it),
/// or the visible folder when Notter may read all of it. None: not now.
pub fn job_folder(data_dir: &Path, settings: &Settings, access: bool) -> Option<PathBuf> {
    if problem(settings, access, |p| p.is_dir()).is_some() {
        return None;
    }
    Some(match visible_folder(settings) {
        Some(visible) => {
            keep_media_private(&visible);
            visible
        }
        None => data_dir.join("notes"),
    })
}

/// The file that tells Android a folder has no photos, videos or music: its
/// pictures stay out of Gallery and Photos, and apps that may see only the
/// phone's media can't read them. Notter skips it like any hidden file, and
/// sync leaves it out.
const NO_MEDIA: &str = ".nomedia";

/// Makes sure the visible notes folder `dir` has its `.nomedia` (it may have
/// been deleted with a file manager). Best effort.
fn keep_media_private(dir: &Path) {
    if let Err(e) = add_no_media(dir) {
        log::warn!(
            "couldn't keep the pictures in {} out of Gallery: {e}",
            dir.display()
        );
    }
}

/// Adds an empty `.nomedia` to `dir` unless one is there.
fn add_no_media(dir: &Path) -> io::Result<()> {
    let file = dir.join(NO_MEDIA);
    if fs::symlink_metadata(&file).is_ok() {
        return Ok(());
    }
    match File::options().write(true).create_new(true).open(&file) {
        Ok(f) => f.sync_all(),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// When no notes folder is open and none was picked (first start, or Android
/// after "All files access" was allowed again): the one to open.
pub fn folder_when_none_open(app: &AppHandle, state: &AppState) -> CmdResult<PathBuf> {
    if cfg!(target_os = "android") {
        startup_folder(app, state).ok_or_else(|| {
            "Notter can't open your notes folder yet. Allow \"All files access\" for Notter first."
                .into()
        })
    } else {
        Ok(crate::commands::default_notes_folder(app))
    }
}

/// Why the visible folder in the settings can't be opened now (None: it can,
/// or the notes are inside Notter). `exists` tells whether a folder is there.
fn problem(
    settings: &Settings,
    access: bool,
    exists: impl Fn(&Path) -> bool,
) -> Option<&'static str> {
    let visible = visible_folder(settings)?;
    if !access {
        Some("access")
    } else if !exists(&visible) {
        Some("missing")
    } else {
        None
    }
}

/// The visible notes folder in the settings (None: the notes are inside Notter).
fn visible_folder(settings: &Settings) -> Option<PathBuf> {
    settings
        .notes_folder
        .as_deref()
        .and_then(shared_storage_path)
}

/// `p` when it names a folder in the phone's shared storage the way Notter
/// does: absolute, under `/storage/`, with no `.` or `..` parts (as Android's
/// Documents folder is, e.g. `/storage/emulated/0/Documents`).
fn shared_storage_path(p: &str) -> Option<PathBuf> {
    // Checked as text: `Path` would quietly drop a `.` or an empty part.
    let plain = p.starts_with("/storage/")
        && p.split('/')
            .skip(1)
            .all(|part| !part.is_empty() && part != "." && part != "..");
    let ok = plain && p.len() < 1024 && !p.contains('\0') && p.split('/').count() >= 4;
    ok.then(|| PathBuf::from(p))
}

// ---- copying the notes safely ------------------------------------------------------

/// What a folder holds: (path inside it, is a folder), sorted. Links and other
/// special files are left out: a notes folder has none, and a link could point
/// anywhere.
fn listing(root: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, bool)>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            // The entry itself, not where a link points.
            let kind = entry.file_type()?;
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .to_path_buf();
            if kind.is_dir() {
                out.push((rel, true));
                walk(root, &path, out)?;
            } else if kind.is_file() {
                out.push((rel, false));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort();
    Ok(out)
}

/// What was copied.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Copied {
    pub files: usize,
    pub bytes: u64,
}

/// Copies everything in `from` into `to` (created; files must not exist
/// there yet): notes, attachments, folders, and hidden ones like `.notter`.
/// Each file is on the disk (synced) before this returns, and keeps its
/// modification time where the storage allows it.
fn copy_tree(from: &Path, to: &Path) -> io::Result<Copied> {
    fs::create_dir_all(to)?;
    let mut copied = Copied::default();
    let mut dirs = vec![to.to_path_buf()];
    for (rel, is_dir) in listing(from)? {
        let dest = to.join(&rel);
        if is_dir {
            fs::create_dir_all(&dest)?;
            dirs.push(dest);
            continue;
        }
        let mut input = File::open(from.join(&rel))?;
        let modified = input.metadata()?.modified().ok();
        let mut output = File::options().write(true).create_new(true).open(&dest)?;
        copied.bytes += io::copy(&mut input, &mut output)?;
        if let Some(t) = modified {
            // When a note changed is in its text; the file's time too spares
            // reading every note again. Not every storage allows setting it.
            let _ = output.set_modified(t);
        }
        output.sync_all()?;
        copied.files += 1;
    }
    // The folders' entries too (best effort: not every storage syncs folders).
    for d in dirs.iter().rev() {
        if let Ok(f) = File::open(d) {
            let _ = f.sync_all();
        }
    }
    Ok(copied)
}

/// Checks that `copy` holds exactly what `original` holds: the same folders
/// and files, byte for byte. The error says what differs.
fn verify_tree(original: &Path, copy: &Path) -> Result<(), String> {
    let read = |p: &Path| listing(p).map_err(|e| format!("Couldn't read {}: {e}", p.display()));
    let (a, b) = (read(original)?, read(copy)?);
    if a != b {
        let odd = a
            .iter()
            .find(|x| !b.contains(x))
            .or_else(|| b.iter().find(|x| !a.contains(x)))
            .map(|(p, _)| p.display().to_string())
            .unwrap_or_default();
        return Err(format!("The copy doesn't match the original ({odd})."));
    }
    for (rel, is_dir) in &a {
        if *is_dir {
            continue;
        }
        let same = same_bytes(&original.join(rel), &copy.join(rel))
            .map_err(|e| format!("Couldn't check {}: {e}", rel.display()))?;
        if !same {
            return Err(format!("{} didn't copy exactly.", rel.display()));
        }
    }
    Ok(())
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = read_full(&mut fa, &mut ba)?;
        let m = read_full(&mut fb, &mut bb)?;
        if ba[..n] != bb[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn read_full(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Is `dir` missing or empty?
fn is_empty_dir(dir: &Path) -> bool {
    match fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_none(),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

/// The hidden folder a move to `to` copies into first, next to it.
fn staging_for(to: &Path) -> Option<PathBuf> {
    let name = to.file_name()?.to_string_lossy().into_owned();
    Some(to.with_file_name(format!(".{name}-moving")))
}

/// Copies the notes folder `from` to `to` (missing or empty, else refused):
/// into a hidden folder next to `to` first, checked against `from` byte for
/// byte, and only then given its name. `from` stays as it is. On any problem
/// `to` stays as it was (a leftover hidden folder is removed by the next try).
/// `no_media` (a visible folder): the copy gets its `.nomedia` before it's
/// given its name, so its pictures never show in Gallery.
fn relocate(from: &Path, to: &Path, no_media: bool) -> Result<Copied, String> {
    if !from.is_dir() {
        return Err(format!(
            "Your notes folder isn't there ({}).",
            from.display()
        ));
    }
    if to.starts_with(from) || from.starts_with(to) {
        return Err("The notes can't move into their own folder.".into());
    }
    if !is_empty_dir(to) {
        return Err(format!(
            "There's already a folder with files in it at {}. Notter doesn't mix your notes into it: move or rename that folder with a file manager, then try again.",
            to.display()
        ));
    }
    let staging = staging_for(to).ok_or("That folder has no name.")?;
    if staging.exists() {
        // Left by a move that was cut short: only ever a copy.
        fs::remove_dir_all(&staging).map_err(|e| {
            format!(
                "Couldn't tidy up after an earlier move ({}): {e}",
                staging.display()
            )
        })?;
    }
    let result = (|| {
        let copied =
            copy_tree(from, &staging).map_err(|e| format!("Couldn't copy your notes: {e}"))?;
        verify_tree(from, &staging)?;
        if no_media {
            add_no_media(&staging).map_err(|e| format!("Couldn't copy your notes: {e}"))?;
        }
        if to.exists() {
            fs::remove_dir(to).map_err(|e| format!("Couldn't use {}: {e}", to.display()))?;
        }
        fs::rename(&staging, to)
            .map_err(|e| format!("Couldn't name the new folder {}: {e}", to.display()))?;
        if let Some(parent) = to.parent()
            && let Ok(d) = File::open(parent)
        {
            let _ = d.sync_all();
        }
        Ok(copied)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

// ---- Android -------------------------------------------------------------------------

#[cfg(target_os = "android")]
mod android {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde::Deserialize;
    use tauri::{AppHandle, Manager};

    use super::*;

    const NEED_ACCESS: &str =
        "Notter needs Android's \"All files access\" for this. Allow it, then try again.";

    /// What NotterPlugin says about shared storage (StorageAccess.kt).
    #[derive(Debug, Default, Deserialize)]
    #[serde(default)]
    pub struct Storage {
        /// Android 11 or newer.
        pub supported: bool,
        /// "All files access" is allowed.
        pub granted: bool,
        /// The phone's Documents folder.
        pub documents: String,
    }

    fn handle(app: &AppHandle) -> tauri::plugin::PluginHandle<tauri::Wry> {
        app.state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone()
    }

    async fn storage(app: &AppHandle) -> Result<Storage, String> {
        handle(app)
            .run_mobile_plugin_async("storageAccess", ())
            .await
            .map_err(|e| e.to_string())
    }

    /// Documents/Notter, from what Android said its Documents folder is.
    fn visible_target(s: &Storage) -> Result<PathBuf, String> {
        shared_storage_path(&s.documents)
            .map(|d| d.join("Notter"))
            .ok_or_else(|| "Couldn't find the phone's Documents folder.".into())
    }

    /// Asks Android itself (no screen needed): "All files access" is allowed
    /// (Android 11+). Used at start, before the page is there.
    pub fn all_files_access() -> bool {
        // The app's start-up has set up the Android context (tao).
        let ctx = ndk_context::android_context();
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }) else {
            return false;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return false;
        };
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")
            .and_then(|v| v.i())
            .unwrap_or(0);
        let granted = sdk >= 30
            && env
                .call_static_method(
                    "android/os/Environment",
                    "isExternalStorageManager",
                    "()Z",
                    &[],
                )
                .and_then(|v| v.z())
                .unwrap_or(false);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
            return false;
        }
        granted
    }

    pub async fn place(app: &AppHandle, state: &AppState) -> Result<NotesPlace, String> {
        let s = storage(app).await?;
        let settings = state.settings();
        let inside = crate::commands::default_notes_folder(app);
        let visible = visible_folder(&settings);
        Ok(NotesPlace {
            supported: s.supported,
            inside: visible.is_none(),
            folder: visible
                .as_ref()
                .unwrap_or(&inside)
                .to_string_lossy()
                .into_owned(),
            visible_folder: visible_target(&s)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            access: s.granted,
            problem: if state.has_library() {
                None
            } else {
                problem(&settings, s.granted, |p| p.is_dir())
            },
        })
    }

    pub async fn request_access(app: &AppHandle) -> Result<bool, String> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Granted {
            granted: bool,
        }
        let g: Granted = handle(app)
            .run_mobile_plugin_async("requestStorageAccess", ())
            .await
            .map_err(|e| e.to_string())?;
        Ok(g.granted)
    }

    /// Clears the "moving" flag however a move ends.
    struct Moving;
    static MOVING: AtomicBool = AtomicBool::new(false);
    impl Drop for Moving {
        fn drop(&mut self) {
            MOVING.store(false, Ordering::SeqCst);
        }
    }

    pub async fn move_notes(
        app: &AppHandle,
        state: &AppState,
        visible: bool,
    ) -> Result<String, String> {
        if MOVING.swap(true, Ordering::SeqCst) {
            return Err("Notter is moving your notes already.".into());
        }
        let _moving = Moving;
        let s = storage(app).await?;
        if !s.supported {
            return Err("A visible notes folder needs Android 11 or newer.".into());
        }
        // Both ways: a visible folder is read or written.
        if !s.granted {
            return Err(NEED_ACCESS.into());
        }
        let inside = crate::commands::default_notes_folder(app);
        let current = visible_folder(&state.settings()).unwrap_or_else(|| inside.clone());
        let target = if visible {
            visible_target(&s)?
        } else {
            inside.clone()
        };
        if current == target {
            return Ok(target.to_string_lossy().into_owned());
        }
        if visible && !confirm_visible(app).await {
            return Err("Your notes stay where they are.".into());
        }
        // Waits for a sync that runs, and none starts until the notes have moved.
        let _no_sync = crate::sync::hold().await;
        let app2 = app.clone();
        let (from, to) = (current.clone(), target.clone());
        tauri::async_runtime::spawn_blocking(move || switch(&app2, &from, &to, visible))
            .await
            .map_err(|e| e.to_string())??;
        drop(_no_sync);
        state.sync.kick();
        log::info!("notes moved to {}", target.display());
        Ok(target.to_string_lossy().into_owned())
    }

    /// Asks once more, in Android's own dialog, before the notes move out to
    /// the visible folder. Settings explains it first, but only this answer
    /// counts: nothing in the app's page can press a button here.
    async fn confirm_visible(app: &AppHandle) -> bool {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog()
            .message(
                "Move your notes to Documents/Notter? Other apps will be able to see and add files there.",
            )
            .title("Move Your Notes?")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Move".into(),
                "Cancel".into(),
            ))
            .show(move |ok| {
                let _ = tx.send(ok);
            });
        rx.await.unwrap_or(false)
    }

    /// Copies, checks, switches, then removes the old copy, with the notes
    /// held still: no edits (the library is locked) and no sync meanwhile.
    fn switch(app: &AppHandle, from: &Path, to: &Path, visible: bool) -> Result<(), String> {
        let state = app.state::<AppState>();
        let lib = state.library().ok();
        let _still = lib
            .as_ref()
            .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()));
        // Moving back inside where an old copy was left (a move cut short
        // after the switch): put it aside, never delete it.
        if !visible && !is_empty_dir(to) {
            let aside = to.with_file_name(format!("notes-before-{}", notter_core::note::now_ms()));
            std::fs::rename(to, &aside).map_err(|e| e.to_string())?;
            log::warn!("kept an old notes folder as {}", aside.display());
        }
        // The visible folder was removed (with a file manager): nothing to
        // copy, only the switch.
        let copy = from.is_dir();
        let history = state.data_dir.join("history");
        // Whether the version history was copied to go with the notes.
        let mut history_copied = false;
        if copy {
            let copied = relocate(from, to, visible)?;
            log::info!("copied {} files ({} bytes)", copied.files, copied.bytes);
            if !visible {
                // Only the visible folder needs it.
                let _ = std::fs::remove_file(to.join(NO_MEDIA));
            }
            match notter_core::HistoryStore::copy_for_moved_folder(&history, from, to) {
                Ok(done) => history_copied = done,
                Err(e) => log::warn!("version history didn't come along: {e}"),
            }
            crate::state::prepare_index(&state.data_dir, to);
        } else {
            std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
            if visible {
                keep_media_private(to);
            }
        }
        // The switch: from here on the notes are at `to`.
        let mut settings = state.settings();
        settings.notes_folder = visible.then(|| to.to_string_lossy().into_owned());
        state.set_settings(settings)?;
        if copy
            && let Err(e) =
                notter_core::sync::notes_folder_moved(&state.data_dir.join("sync"), from, to)
        {
            log::warn!("sync will compare all notes once: {e}");
        }
        if lib.is_some() {
            state.open_library(app, to)?;
        }
        // The old copy goes.
        if copy {
            if let Err(e) = std::fs::remove_dir_all(from) {
                log::warn!(
                    "couldn't remove the old notes folder {}: {e}",
                    from.display()
                );
            }
            // The old history goes only once its copy is made: if copying
            // failed, it is kept rather than losing every version.
            let file = notter_core::HistoryStore::file_for(&history, from);
            if history_copied && file != notter_core::HistoryStore::file_for(&history, to) {
                for suffix in ["", "-wal", "-shm"] {
                    let mut name = file.clone().into_os_string();
                    name.push(suffix);
                    let _ = std::fs::remove_file(PathBuf::from(name));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(root: &Path) {
        let w = |rel: &str, text: &[u8]| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        w("Plan.md", b"---\nid: A\n---\n# Plan\n");
        w("Work/Deep/Note.md", b"# Deep\n");
        w("_attachments/photo.png", &[0u8, 1, 2, 255, 254]);
        w(".notter/folder-colors.json", b"{}");
        w(".trash/Old.md", b"# Old\n");
        fs::create_dir_all(root.join("Empty folder")).unwrap();
    }

    #[test]
    fn moving_copies_everything_and_checks_it() {
        let tmp = tempdir();
        let (from, to) = (tmp.join("notes"), tmp.join("Documents/Notter"));
        tree(&from);
        let copied = relocate(&from, &to, false).unwrap();
        assert_eq!(copied.files, 5);
        assert_eq!(listing(&from).unwrap(), listing(&to).unwrap());
        assert!(to.join("Empty folder").is_dir());
        assert_eq!(
            fs::read(to.join("_attachments/photo.png")).unwrap(),
            [0, 1, 2, 255, 254]
        );
        verify_tree(&from, &to).unwrap();
        // The original stays until the app has switched; no hidden folder is left.
        assert!(from.join("Plan.md").is_file());
        assert!(!tmp.join("Documents/.Notter-moving").exists());
        // Times are kept.
        let t = |p: &Path| fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(t(&from.join("Plan.md")), t(&to.join("Plan.md")));
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn the_visible_folder_keeps_its_pictures_out_of_gallery() {
        let tmp = tempdir();
        let (from, to) = (tmp.join("notes"), tmp.join("Documents/Notter"));
        tree(&from);
        relocate(&from, &to, true).unwrap();
        assert_eq!(fs::read(to.join(".nomedia")).unwrap(), b"");
        assert!(!from.join(".nomedia").exists());
        // Already there: left as it is (and put back if it's gone).
        add_no_media(&to).unwrap();
        fs::remove_file(to.join(".nomedia")).unwrap();
        keep_media_private(&to);
        assert!(to.join(".nomedia").is_file());
        // Notter itself sees neither a note nor a picture in it.
        let mut lib = notter_core::Library::open_in_memory(&to).unwrap();
        lib.rescan().unwrap();
        let mut paths: Vec<_> = lib.list().into_iter().map(|m| m.path).collect();
        paths.sort();
        assert_eq!(paths, [".trash/Old.md", "Plan.md", "Work/Deep/Note.md"]);
        assert_eq!(lib.list_attachments().unwrap(), ["photo.png"]);
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn a_folder_with_files_is_never_mixed_into() {
        let tmp = tempdir();
        let (from, to) = (tmp.join("notes"), tmp.join("Notter"));
        tree(&from);
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("mine.txt"), b"keep").unwrap();
        let e = relocate(&from, &to, false).unwrap_err();
        assert!(e.contains("already a folder"), "{e}");
        assert_eq!(fs::read(to.join("mine.txt")).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&to).unwrap().count(), 1);
        // An empty folder is fine.
        fs::remove_file(to.join("mine.txt")).unwrap();
        relocate(&from, &to, false).unwrap();
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn a_move_cut_short_is_tidied_up_by_the_next() {
        let tmp = tempdir();
        let (from, to) = (tmp.join("notes"), tmp.join("Notter"));
        tree(&from);
        // A half copy from before (Notter was stopped while copying).
        fs::create_dir_all(tmp.join(".Notter-moving/Work")).unwrap();
        fs::write(tmp.join(".Notter-moving/Plan.md"), b"half").unwrap();
        relocate(&from, &to, false).unwrap();
        assert_eq!(
            fs::read(to.join("Plan.md")).unwrap(),
            fs::read(from.join("Plan.md")).unwrap()
        );
        assert!(!tmp.join(".Notter-moving").exists());
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn checking_finds_any_difference() {
        let tmp = tempdir();
        let (a, b) = (tmp.join("a"), tmp.join("b"));
        tree(&a);
        copy_tree(&a, &b).unwrap();
        verify_tree(&a, &b).unwrap();
        fs::write(b.join("Work/Deep/Note.md"), b"# Deap\n").unwrap();
        assert!(verify_tree(&a, &b).unwrap_err().contains("Note.md"));
        fs::write(b.join("Work/Deep/Note.md"), b"# Deep\n").unwrap();
        fs::write(b.join("extra.md"), b"").unwrap();
        assert!(verify_tree(&a, &b).unwrap_err().contains("extra.md"));
        fs::remove_file(b.join("extra.md")).unwrap();
        fs::remove_file(b.join(".notter/folder-colors.json")).unwrap();
        assert!(verify_tree(&a, &b).is_err());
        let _ = fs::remove_dir_all(tmp);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let tmp = tempdir();
        let (from, to) = (tmp.join("notes"), tmp.join("Notter"));
        tree(&from);
        fs::create_dir_all(tmp.join("secret")).unwrap();
        fs::write(tmp.join("secret/key"), b"x").unwrap();
        std::os::unix::fs::symlink(tmp.join("secret"), from.join("link")).unwrap();
        relocate(&from, &to, false).unwrap();
        assert!(!to.join("link").exists());
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn only_shared_storage_folders_are_visible_folders() {
        assert_eq!(
            shared_storage_path("/storage/emulated/0/Documents/Notter"),
            Some(PathBuf::from("/storage/emulated/0/Documents/Notter"))
        );
        for no in [
            "/data/user/0/io.github.dhairyavyas.notter/notes",
            "/storage/emulated/0/../../data/x",
            "/storage/./emulated/0/Documents",
            "storage/emulated/0/Documents",
            "/storage",
            "",
            "/storage/emulated/0/Docu\0ments",
        ] {
            assert_eq!(shared_storage_path(no), None, "{no}");
        }
    }

    #[test]
    fn the_visible_folder_opens_only_when_it_can() {
        let mut s = Settings::default();
        // Inside Notter: always fine.
        assert_eq!(problem(&s, false, |_| false), None);
        s.notes_folder = Some("/data/user/0/x/notes".into());
        assert_eq!(problem(&s, false, |_| false), None);
        s.notes_folder = Some("/storage/emulated/0/Documents/Notter".into());
        assert_eq!(problem(&s, true, |_| true), None);
        assert_eq!(problem(&s, false, |_| true), Some("access"));
        assert_eq!(problem(&s, true, |_| false), Some("missing"));
    }

    fn tempdir() -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "notter-place-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
}
