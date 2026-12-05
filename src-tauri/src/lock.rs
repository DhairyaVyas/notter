//! Password-locked notes: the commands the UI calls, around
//! `notter_core::lock::Session` (the key session lives only in memory; the
//! password and keys never go back to the UI).
//!
//! * One password for all locked notes; entering it once unlocks them all.
//! * The session locks on "Lock now", when the app quits or its window is
//!   closed (Notter may keep running in the tray), and after 15 minutes
//!   without locked-note activity (opening, saving, locking, unlocking). A
//!   `lock-status` event tells the UI whenever it changes.
//! * `<app data>/lock.json` holds this device's password check and hint.
//! * Pictures and files of locked notes are decrypted in memory for the
//!   editor; a file opened in another app is decrypted into a private
//!   folder in the app's cache, emptied when the session locks and at start.
//! * Plain conflict copies of notes locked on another device (held back
//!   from sync) are locked as soon as the session is unlocked.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use notter_core::library::Reencrypted;
use notter_core::lock::{
    self, IDLE_TIMEOUT, KeyInfo, LockKey, OpenedFile, Secret, Session, Verifier,
};
use notter_core::{Library, NoteDoc, NoteMeta};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::state::{AppState, LIBRARY_CHANGED, SharedLibrary};

type CmdResult<T> = Result<T, String>;

/// Event sent whenever the session locks or unlocks; payload: [`LockStatus`].
pub const LOCK_STATUS: &str = "lock-status";
const LOCK_FILE: &str = "lock.json";

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LockStatus {
    /// A password exists: set up on this device, or locked notes came from another one.
    pub has_password: bool,
    /// Locked notes open without asking for the password.
    pub unlocked: bool,
    pub hint: Option<String>,
    /// Unlocked with a password shorter than 8 characters (set up before
    /// that rule): Settings suggests changing it.
    pub short_password: bool,
    /// Unlocked, but some locked notes use a different (maybe newer) password
    /// that this one doesn't open: they stay closed until it is typed.
    pub other_password: bool,
}

pub struct LockState {
    session: Mutex<Session>,
}

impl LockState {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join(LOCK_FILE);
        let verifier = Verifier::load(&path).unwrap_or_else(|e| {
            log::warn!("ignoring the locked-notes password check: {e}");
            None
        });
        Self {
            session: Mutex::new(Session::new(path, verifier)),
        }
    }

    // Lock order: the session first, then the library.
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Runs `f` on a blocking thread (Argon2 takes a moment) with the app state
/// and the session, after locking the session if it was idle too long.
pub(crate) async fn with_session<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle, &AppState, &mut Session) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut session = state.lock.session();
        if session.expire_if_idle(IDLE_TIMEOUT) {
            emit_status(&app, &state, &session);
        }
        f(&app, &state, &mut session)
    })
    .await
    .map_err(err)?
}

pub(crate) fn lib_lock(lib: &SharedLibrary) -> CmdResult<MutexGuard<'_, Library>> {
    lib.lock().map_err(err)
}

fn status_of(state: &AppState, session: &Session) -> LockStatus {
    let has_locked_notes = state
        .library()
        .ok()
        .is_some_and(|l| l.lock().map(|l| l.has_locked_notes()).unwrap_or(false));
    LockStatus {
        has_password: session.has_verifier() || has_locked_notes,
        unlocked: session.is_unlocked(),
        hint: session.hint().map(str::to_string),
        short_password: session.short_password(),
        other_password: session.other_password(),
    }
}

fn emit_status(app: &AppHandle, state: &AppState, session: &Session) -> LockStatus {
    let s = status_of(state, session);
    if !session.is_unlocked() {
        // Files decrypted to open in other apps go with the session.
        forget_open_files(app);
    }
    let _ = app.emit(LOCK_STATUS, s.clone());
    s
}

/// The keys of all locked notes (read from their files).
fn note_keys(lib: Option<&SharedLibrary>) -> Vec<KeyInfo> {
    lib.and_then(|l| l.lock().ok().map(|l| l.locked_key_infos()))
        .unwrap_or_default()
}

fn secret(password: Option<String>) -> Option<Secret> {
    password.filter(|p| !p.is_empty()).map(Secret::new)
}

/// Makes sure the session can open note `id` (see `Session::ensure_key`).
fn ensure_key(
    app: &AppHandle,
    state: &AppState,
    session: &mut Session,
    lib: &SharedLibrary,
    id: &str,
    password: Option<String>,
) -> CmdResult<()> {
    let info = lib_lock(lib)?.locked_key_info(id).map_err(err)?;
    ensure_key_info(app, state, session, lib, &info, password)
}

/// Makes sure the session holds the key `info` describes (a locked note, or
/// a locked version in history).
pub(crate) fn ensure_key_info(
    app: &AppHandle,
    state: &AppState,
    session: &mut Session,
    lib: &SharedLibrary,
    info: &KeyInfo,
    password: Option<String>,
) -> CmdResult<()> {
    let password = secret(password);
    let unlocked = session
        .ensure_key(info, password.as_ref(), || note_keys(Some(lib)))
        .map_err(err)?;
    if unlocked {
        emit_status(app, state, session);
        lock_held(app, state, session);
    }
    Ok(())
}

/// Derives the key note `id` needs from the session's password without
/// holding the session (Argon2 takes a moment), so other locked-note calls
/// don't wait behind it. Does nothing if it isn't needed.
async fn prederive(app: &AppHandle, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let Ok(lib) = state.library() else { return };
        let Ok(info) = lib_lock(&lib).and_then(|l| l.locked_key_info(&id).map_err(err)) else {
            return;
        };
        let password = {
            let mut s = state.lock.session();
            if !s.ring().needs_derive(&info) {
                return;
            }
            s.ring().password()
        };
        let Some(password) = password else { return };
        if let Ok(key) = LockKey::derive(password.as_bytes(), info.spec) {
            state.lock.session().ring().insert_derived(&password, key);
        }
    })
    .await;
}

/// Locks the held conflict copies (see `notter_core::lock::hold_copy`) once
/// the session can: they sync from then on.
fn lock_held(app: &AppHandle, state: &AppState, session: &mut Session) {
    if !session.is_unlocked() {
        return;
    }
    let Ok(lib) = state.library() else { return };
    // Busy (a big sync or scan): the next check does it.
    let Ok(mut l) = lib.try_lock() else { return };
    if l.held_notes().is_empty() {
        return;
    }
    match l.lock_held(session.ring()) {
        Ok(done) if !done.is_empty() => {
            drop(l);
            let changes = notter_core::Changes {
                changed: done.into_iter().map(|m| m.id).collect(),
                ..Default::default()
            };
            let _ = app.emit(LIBRARY_CHANGED, changes);
            state.sync.edited();
        }
        Ok(_) => {}
        Err(e) => log::warn!("couldn't lock a held conflict copy: {e}"),
    }
}

// ---- pictures and files of locked notes --------------------------------------

/// Where files of locked notes are decrypted to open them in another app.
/// Android hands files over from the cache (through the FileProvider).
fn open_files_dir(app: &AppHandle) -> Option<PathBuf> {
    let cache = app.path().app_cache_dir().ok()?;
    Some(if cfg!(target_os = "android") {
        cache.join("open").join("locked")
    } else {
        cache.join("locked-open")
    })
}

/// Deletes the decrypted copies of locked files (a file an app still has
/// open may stay until the next start, on Windows). Android: also the note
/// and backup last handed to another app through the share sheet (they're
/// made in the cache: `export_note`, `export_zip_share`), as a shared note
/// may be a locked note's text. (An app that is reading one still finishes.)
pub(crate) fn forget_open_files(app: &AppHandle) {
    if let Some(dir) = open_files_dir(app) {
        let _ = std::fs::remove_dir_all(dir);
    }
    #[cfg(target_os = "android")]
    if let Ok(cache) = app.path().app_cache_dir() {
        for shared in ["share", "backup"] {
            let _ = std::fs::remove_dir_all(cache.join(shared));
        }
    }
}

/// A new private folder for one decrypted file.
pub(crate) fn open_file_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = open_files_dir(app)
        .ok_or("No folder for opened files")?
        .join(format!("{nanos:x}"));
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(&dir).map_err(err)?;
    Ok(dir)
}

/// The file a link to a locked file in note `id` points to, decrypted in
/// memory (`None` for any other link). Needs the session: unlocked, or
/// holding the key of the (locked) note. A plain copy the file replaced
/// (when its note was locked on another device) is let go here too.
pub(crate) async fn open_locked_link(
    app: &AppHandle,
    id: &str,
    href: &str,
) -> CmdResult<Option<OpenedFile>> {
    let Some((name, key)) = lock::parse_file_link(href) else {
        return Ok(None);
    };
    const MAX: u64 = 200 * 1024 * 1024;
    let path = crate::commands::attachment_path(&app.state::<AppState>(), id, href)?;
    let size = std::fs::metadata(&path).map_err(err)?.len();
    if size > MAX {
        return Err("This file is too big to open in Notter (the limit is 200 MB).".into());
    }
    let id = id.to_string();
    with_session(app.clone(), move |_, state, session| {
        let lib = state.library()?;
        let mut l = lib_lock(&lib)?;
        let allowed = match l.get(&id) {
            None => return Err("Note not found".into()),
            Some(m) if m.locked => l
                .locked_key_info(&id)
                .is_ok_and(|info| session.ring().cached(&info).is_some()),
            Some(_) => session.is_unlocked(),
        };
        if !allowed {
            return Err(lock::session_locked().to_string());
        }
        let file = l.open_locked_file(&name, &key).map_err(err)?;
        if !file.replaces.is_empty() && l.has_attachment(&file.replaces) {
            l.retire_if_unused(&file.replaces, session.ring());
        }
        session.touch();
        Ok(Some(file))
    })
    .await
}

// ---- commands ------------------------------------------------------------------

/// A picture or file of a locked note that ended up in plain note `id`
/// (copied and pasted): a plain copy of its own, so the link's key never
/// lands in plain text. Returns the link to use instead.
#[tauri::command]
pub async fn unlocked_file_copy(app: AppHandle, id: String, href: String) -> CmdResult<String> {
    let Some(file) = open_locked_link(&app, &id, &href).await? else {
        return Ok(href);
    };
    let state = app.state::<AppState>();
    let lib = state.library()?;
    let mut l = lib_lock(&lib)?;
    if l.get(&id).is_none_or(|m| m.locked) {
        return Err("Only for notes that aren't locked.".into());
    }
    let link = l.save_attachment(&id, &file.data, &file.ext).map_err(err)?;
    state.sync.edited();
    Ok(link)
}

#[tauri::command]
pub async fn lock_status(app: AppHandle) -> CmdResult<LockStatus> {
    with_session(app, |_, state, session| Ok(status_of(state, session))).await
}

/// First-time setup of the password for locked notes. Leaves the session unlocked.
#[tauri::command]
pub async fn set_lock_password(
    app: AppHandle,
    password: String,
    hint: String,
) -> CmdResult<LockStatus> {
    with_session(app, move |app, state, session| {
        let has_locked_notes = status_of(state, session).has_password;
        session
            .set_password(Secret::new(password), &hint, has_locked_notes)
            .map_err(err)?;
        Ok(emit_status(app, state, session))
    })
    .await
}

/// Checks the password and unlocks the session. The slow part (Argon2) runs
/// without holding the session, so other calls don't wait for it.
#[tauri::command]
pub async fn unlock_session(app: AppHandle, password: String) -> CmdResult<LockStatus> {
    let password = Secret::new(password);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let notes = note_keys(state.library().ok().as_ref());
        let plan = {
            let mut s = state.lock.session();
            if s.expire_if_idle(IDLE_TIMEOUT) {
                emit_status(&app, &state, &s);
            }
            s.plan_unlock(notes, None).map_err(err)?
        };
        let Some(resolved) = plan.resolve(password.as_bytes()).map_err(err)? else {
            return Err(lock::wrong_password().to_string());
        };
        let mut s = state.lock.session();
        s.finish_unlock(&password, &plan, resolved).map_err(err)?;
        let status = emit_status(&app, &state, &s);
        lock_held(&app, &state, &mut s);
        Ok(status)
    })
    .await
    .map_err(err)?
}

/// "Lock now".
#[tauri::command]
pub async fn lock_session(app: AppHandle) -> CmdResult<LockStatus> {
    with_session(app, |app, state, session| {
        session.lock();
        Ok(emit_status(app, state, session))
    })
    .await
}

/// Locks a note (its pictures and files too). `password` is only needed
/// while the session is locked (it then unlocks the session too).
#[tauri::command]
pub async fn lock_note(
    app: AppHandle,
    id: String,
    password: Option<String>,
) -> CmdResult<NoteMeta> {
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        let password = secret(password);
        if session
            .ensure_unlocked(password.as_ref(), || note_keys(Some(&lib)))
            .map_err(err)?
        {
            emit_status(app, state, session);
        }
        let meta = lib_lock(&lib)?
            .lock_note(&id, session.ring())
            .map_err(err)?;
        session.touch();
        state.sync.edited();
        lock_held(app, state, session);
        #[cfg(desktop)]
        crate::addons::forget_index(&state.data_dir);
        Ok(meta)
    })
    .await
}

/// Decrypts a locked note for the editor (`body` is the plain Markdown;
/// `warning` if its encrypted part was made for another note). A note locked
/// by an older version is brought up to date first (see
/// `Library::upgrade_locked`).
#[tauri::command]
pub async fn read_locked_note(
    app: AppHandle,
    id: String,
    password: Option<String>,
) -> CmdResult<NoteDoc> {
    prederive(&app, &id).await;
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        ensure_key(app, state, session, &lib, &id, password)?;
        let mut l = lib_lock(&lib)?;
        match l.upgrade_locked(&id, session.ring()) {
            Ok(true) => state.sync.edited(),
            Ok(false) => {}
            // It still opens as it is; next time it's tried again.
            Err(e) => log::warn!("couldn't update locked note {id}: {e}"),
        }
        let doc = l.read_locked(&id, session.ring()).map_err(err)?;
        session.touch();
        Ok(doc)
    })
    .await
}

/// Autosave of a locked note (encrypted again before it touches the disk).
/// If the note isn't locked any more (unlocked on another device while it
/// was being edited) the text goes into a new locked note, which is
/// returned: its id differs from `id`.
#[tauri::command]
pub async fn save_locked_note(app: AppHandle, id: String, body: String) -> CmdResult<NoteMeta> {
    prederive(&app, &id).await;
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        let still_locked = lib_lock(&lib)?.get(&id).is_some_and(|m| m.locked);
        if still_locked {
            // Derives the key now if needed, not while holding the library lock.
            ensure_key(app, state, session, &lib, &id, None)?;
        }
        let meta = lib_lock(&lib)?
            .save_locked(&id, &body, session.ring())
            .map_err(err)?;
        session.touch();
        state.sync.edited();
        Ok(meta)
    })
    .await
}

/// The plain save route found the note locked (locked on another device
/// while it was being edited): the editor's text goes into a new locked
/// note, never over the locked one and never as plain text.
pub(crate) async fn save_as_locked_copy(
    app: AppHandle,
    id: String,
    body: String,
) -> CmdResult<NoteMeta> {
    with_session(app, move |_, state, session| {
        let lib = state.library()?;
        let meta = lib_lock(&lib)?
            .save_as_locked_copy(&id, &body, session.ring())
            .map_err(|e| match e {
                notter_core::Error::Auth(_) => {
                    "This note was locked on another device. Unlock locked notes to keep your changes \
                     (they are saved as a new locked note)."
                        .to_string()
                }
                e => e.to_string(),
            })?;
        session.touch();
        state.sync.edited();
        Ok(meta)
    })
    .await
}

/// Turns a locked note back into a normal note (its pictures and files
/// become plain files again).
#[tauri::command]
pub async fn remove_note_lock(
    app: AppHandle,
    id: String,
    password: Option<String>,
) -> CmdResult<NoteMeta> {
    prederive(&app, &id).await;
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        ensure_key(app, state, session, &lib, &id, password)?;
        let meta = lib_lock(&lib)?
            .remove_lock(&id, session.ring())
            .map_err(err)?;
        session.touch();
        state.sync.edited();
        Ok(meta)
    })
    .await
}

/// Changes the password: every locked note the old (or already the new)
/// password opens is encrypted with the new one. `skipped` lists notes that
/// use yet another password (they keep it). Leaves the session unlocked.
#[tauri::command]
pub async fn change_lock_password(
    app: AppHandle,
    old_password: String,
    new_password: String,
    hint: String,
) -> CmdResult<Reencrypted> {
    with_session(app, move |app, state, session| {
        let lib = state.library().ok();
        let notes = note_keys(lib.as_ref());
        let result = session
            .change_password(
                Secret::new(old_password),
                Secret::new(new_password),
                &hint,
                &notes,
                |keys, new_key| match &lib {
                    Some(lib) => lib
                        .lock()
                        .map_err(|e| notter_core::Error::Other(e.to_string()))?
                        .reencrypt_locked(keys, new_key),
                    None => Ok(Reencrypted::default()),
                },
            )
            .map_err(err)?;
        emit_status(app, state, session);
        if result.reencrypted > 0 {
            state.sync.edited();
        }
        lock_held(app, state, session);
        Ok(result)
    })
    .await
}

/// Locks the session after 15 idle minutes even if the UI never calls in,
/// and locks held conflict copies that sync brought while unlocked.
/// Decrypted and shared files left from the last run are deleted first.
pub fn start(app: AppHandle) {
    forget_open_files(&app);
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            let state = app.state::<AppState>();
            let mut session = match state.lock.session.try_lock() {
                Ok(g) => g,
                Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
                // Busy means in use: check again next time.
                Err(std::sync::TryLockError::WouldBlock) => continue,
            };
            if session.expire_if_idle(IDLE_TIMEOUT) {
                emit_status(&app, &state, &session);
            }
            lock_held(&app, &state, &mut session);
        }
    });
}
