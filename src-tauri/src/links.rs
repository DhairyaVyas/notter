//! Links between notes (`[[Title]]`) and `#tags`: the commands the UI calls.
//! The rules and the index live in `notter_core::links`; see the `Library`
//! methods there for the details of each answer.

use notter_core::{Backlink, NoteMeta, OutgoingLink, TagCount};
use tauri::State;

use crate::commands::{mutate, with_lib};
use crate::state::AppState;

type CmdResult<T> = Result<T, String>;

/// Every tag with its note count (nested tags also count for their parents),
/// in tree order: "work", "work/meetings", "work-x".
#[tauri::command]
pub async fn list_tags(state: State<'_, AppState>) -> CmdResult<Vec<TagCount>> {
    with_lib(&state, |l| l.tags())
}

/// Ids of the notes tagged `tag` or a tag nested under it, most recent first.
#[tauri::command]
pub async fn notes_with_tag(state: State<'_, AppState>, tag: String) -> CmdResult<Vec<String>> {
    with_lib(&state, |l| l.notes_with_tag(&tag))
}

/// The notes linking to note `id`, with the line holding the link.
#[tauri::command]
pub async fn backlinks(state: State<'_, AppState>, id: String) -> CmdResult<Vec<Backlink>> {
    with_lib(&state, |l| l.backlinks(&id))
}

/// The links in note `id`, each with the note it opens (or none).
#[tauri::command]
pub async fn outgoing_links(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Vec<OutgoingLink>> {
    with_lib(&state, |l| l.outgoing_links(&id))
}

/// The note `[[title]]` opens, if there is one.
#[tauri::command]
pub async fn resolve_link(state: State<'_, AppState>, title: String) -> CmdResult<Option<String>> {
    with_lib(&state, |l| l.resolve_link(&title))
}

/// After a note's title changed from `old_title` to `new_title`: points the
/// links to it at the new title. Returns the notes that changed (reload the
/// open note if it is one of them).
#[tauri::command]
pub async fn rename_links(
    state: State<'_, AppState>,
    old_title: String,
    new_title: String,
) -> CmdResult<Vec<NoteMeta>> {
    mutate(&state, |l| {
        let ids = l.rename_links(&old_title, &new_title)?;
        Ok(ids.iter().filter_map(|id| l.get(id).cloned()).collect())
    })
}
