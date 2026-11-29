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

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use notter_core::library::Reencrypted;
use notter_core::lock::{self, IDLE_TIMEOUT, KeyInfo, Secret, Session, Verifier};
use notter_core::{Library, NoteDoc, NoteMeta};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::state::{AppState, SharedLibrary};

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
    }
}

fn emit_status(app: &AppHandle, state: &AppState, session: &Session) -> LockStatus {
    let s = status_of(state, session);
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
    }
    Ok(())
}

// ---- commands ------------------------------------------------------------------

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

#[tauri::command]
pub async fn unlock_session(app: AppHandle, password: String) -> CmdResult<LockStatus> {
    with_session(app, move |app, state, session| {
        let lib = state.library().ok();
        if session
            .unlock(&Secret::new(password), &note_keys(lib.as_ref()), None)
            .map_err(err)?
        {
            Ok(emit_status(app, state, session))
        } else {
            Err(lock::wrong_password().to_string())
        }
    })
    .await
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

/// Locks a note. `password` is only needed while the session is locked (it
/// then unlocks the session too).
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
        Ok(meta)
    })
    .await
}

/// Decrypts a locked note for the editor (`body` is the plain Markdown).
#[tauri::command]
pub async fn read_locked_note(
    app: AppHandle,
    id: String,
    password: Option<String>,
) -> CmdResult<NoteDoc> {
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        ensure_key(app, state, session, &lib, &id, password)?;
        let doc = lib_lock(&lib)?
            .read_locked(&id, session.ring())
            .map_err(err)?;
        session.touch();
        Ok(doc)
    })
    .await
}

/// Autosave of a locked note (encrypted again before it touches the disk).
#[tauri::command]
pub async fn save_locked_note(app: AppHandle, id: String, body: String) -> CmdResult<NoteMeta> {
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        // Derives the key now if needed, not while holding the library lock.
        ensure_key(app, state, session, &lib, &id, None)?;
        let meta = lib_lock(&lib)?
            .save_locked(&id, &body, session.ring())
            .map_err(err)?;
        session.touch();
        state.sync.edited();
        Ok(meta)
    })
    .await
}

/// Turns a locked note back into a normal note.
#[tauri::command]
pub async fn remove_note_lock(
    app: AppHandle,
    id: String,
    password: Option<String>,
) -> CmdResult<NoteMeta> {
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
        Ok(result)
    })
    .await
}

/// Locks the session after 15 idle minutes even if the UI never calls in.
pub fn start(app: AppHandle) {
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
        }
    });
}
