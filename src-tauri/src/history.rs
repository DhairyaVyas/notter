//! Version history: the commands the UI calls, around notter-core's
//! `history` module (versions live in `<app data>/history`, one database per
//! notes folder; the library saves them by itself on edits, sync, changes by
//! other programs, restores and permanent deletes).

use notter_core::NoteMeta;
use notter_core::history::{DeletedNote, Version, VersionDoc};
use tauri::{AppHandle, State};

use crate::commands::{mutate, with_lib};
use crate::lock::{ensure_key_info, lib_lock, with_session};
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The saved versions of a note, newest first. `current` marks the one with
/// the note's current text. Also works for notes deleted permanently.
#[tauri::command]
pub async fn list_versions(state: State<'_, AppState>, id: String) -> CmdResult<Vec<Version>> {
    with_lib(&state, |l| l.versions(&id))
}

/// One version's text. A locked version comes back encrypted (`locked`
/// true); show it with `read_locked_version`.
#[tauri::command]
pub async fn read_version(
    state: State<'_, AppState>,
    id: String,
    ts: i64,
) -> CmdResult<VersionDoc> {
    with_lib(&state, |l| l.read_version(&id, ts))
}

/// A locked version, decrypted with the locked-notes session. `password`
/// while the session is locked, or when the error says the version uses a
/// different password (one from before a password change).
#[tauri::command]
pub async fn read_locked_version(
    app: AppHandle,
    id: String,
    ts: i64,
    password: Option<String>,
) -> CmdResult<VersionDoc> {
    with_session(app, move |app, state, session| {
        let lib = state.library()?;
        let info = lib_lock(&lib)?.version_key_info(&id, ts).map_err(err)?;
        ensure_key_info(app, state, session, &lib, &info, password)?;
        let doc = lib_lock(&lib)?
            .read_locked_version(&id, ts, session.ring())
            .map_err(err)?;
        session.touch();
        Ok(doc)
    })
    .await
}

/// Puts a version back (the current text is saved in history first, so it
/// can be undone). For a note deleted permanently, brings it back.
#[tauri::command]
pub async fn restore_version(
    state: State<'_, AppState>,
    id: String,
    ts: i64,
) -> CmdResult<NoteMeta> {
    mutate(&state, |l| l.restore_version(&id, ts))
}

/// Notes deleted permanently (or deleted outside the app) whose versions are
/// still kept (for 90 days after the deletion).
#[tauri::command]
pub async fn deleted_notes_with_history(state: State<'_, AppState>) -> CmdResult<Vec<DeletedNote>> {
    with_lib(&state, |l| l.deleted_notes_with_history())
}
