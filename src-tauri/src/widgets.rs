//! Android home-screen widgets (gen/android/.../Widgets.kt): a notes list
//! (pinned, recent or one folder) and quick buttons (new note, today's note,
//! last note, search).
//!
//! The UI (src/lib/widgets.svelte.ts) hands the widgets what the lists show
//! whenever the notes change, and takes the action of a tapped widget. These
//! commands do nothing on other systems.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// A widget was tapped while Notter runs (call `take_widget_action`).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const WIDGET_TAP_EVENT: &str = "widget-tapped";
/// A notes list widget now shows another folder: send the widgets their notes again.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const WIDGETS_CHANGED_EVENT: &str = "widgets-changed";

/// Which notes the widgets need.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetSources {
    /// A notes list widget is on the home screen.
    pub lists: bool,
    /// Folders shown by notes list widgets.
    pub folders: Vec<String>,
}

/// What a tapped widget asked for: `new`, `today`, `last`, `search` or `open` (with `note`).
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetAction {
    pub what: Option<String>,
    pub note: Option<String>,
    pub folder: Option<String>,
}

/// Notes per list (a big widget shows about 8).
const PER_LIST: usize = 25;

/// What the notes list widgets show, as the app sends it (src/lib/widgetData.ts,
/// which this follows): the newest notes first, notes in Recently Deleted left
/// out, a locked note without its text; `shown` are the folders widgets show.
/// Pinned and Recent show what All Notes shows (not notes in `hidden` folders).
/// The background sync (background_sync.rs) uses it while Notter is closed.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn widget_data<'a>(
    notes: impl Iterator<Item = &'a notter_core::NoteMeta>,
    mut folders: Vec<String>,
    shown: &[String],
    hidden: &notter_core::hidden_folders::HiddenFolders,
) -> serde_json::Value {
    let mut live: Vec<&notter_core::NoteMeta> = notes.filter(|m| m.deleted.is_none()).collect();
    live.sort_by_key(|m| std::cmp::Reverse(m.updated));
    let row = |m: &&notter_core::NoteMeta| {
        let preview: String = if m.locked {
            String::new()
        } else {
            m.preview.chars().take(140).collect()
        };
        serde_json::json!({
            "id": m.id,
            "title": m.title,
            "preview": preview,
            "updated": m.updated,
            "pinned": m.pinned,
            "locked": m.locked,
        })
    };
    let list = |keep: &dyn Fn(&notter_core::NoteMeta) -> bool| -> Vec<serde_json::Value> {
        live.iter()
            .filter(|m| keep(m))
            .take(PER_LIST)
            .map(row)
            .collect()
    };
    let in_hidden =
        |m: &notter_core::NoteMeta| notter_core::hidden_folders::hides(hidden, &m.folder);
    let by_folder: serde_json::Map<String, serde_json::Value> = shown
        .iter()
        .map(|f| (f.clone(), list(&|m| m.folder == *f).into()))
        .collect();
    folders.sort_by_key(|f| f.to_lowercase());
    serde_json::json!({
        "folders": folders,
        "pinned": list(&|m| m.pinned && !in_hidden(m)),
        "recent": list(&|m| !in_hidden(m)),
        "byFolder": by_folder,
    })
}

/// Hands the widgets what their lists show (JSON, see Widgets.kt).
#[tauri::command]
pub async fn widgets_update(app: AppHandle, data: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return android::handle(&app)
        .run_mobile_plugin_async::<serde_json::Value>(
            "updateWidgets",
            serde_json::json!({ "data": data }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string());
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, data);
        Ok(())
    }
}

/// Which notes the widgets on the home screen need (none on other systems).
#[tauri::command]
pub async fn widget_sources(app: AppHandle) -> Result<WidgetSources, String> {
    #[cfg(target_os = "android")]
    {
        android::listen(&app).await;
        return android::handle(&app)
            .run_mobile_plugin_async("widgetSources", ())
            .await
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(WidgetSources::default())
    }
}

/// The widget tap since the last call, if any.
#[tauri::command]
pub async fn take_widget_action(app: AppHandle) -> Result<Option<WidgetAction>, String> {
    #[cfg(target_os = "android")]
    {
        android::listen(&app).await;
        let a: WidgetAction = android::handle(&app)
            .run_mobile_plugin_async("takeWidgetAction", ())
            .await
            .map_err(|e| e.to_string())?;
        return Ok(a.what.is_some().then_some(a));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(None)
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, Emitter, Manager};

    use super::{WIDGET_TAP_EVENT, WIDGETS_CHANGED_EVENT};

    pub fn handle(app: &AppHandle) -> tauri::plugin::PluginHandle<tauri::Wry> {
        app.state::<crate::mobile::NotterMobile<tauri::Wry>>()
            .0
            .clone()
    }

    /// Asks NotterPlugin (once) to say when a widget is tapped, or a notes
    /// list widget is set to another folder, while Notter runs.
    pub async fn listen(app: &AppHandle) {
        static LISTENING: AtomicBool = AtomicBool::new(false);
        if LISTENING.swap(true, Ordering::SeqCst) {
            return;
        }
        for (event, ui_event) in [
            ("widget", WIDGET_TAP_EVENT),
            ("widgets", WIDGETS_CHANGED_EVENT),
        ] {
            let emitter = app.clone();
            let channel = tauri::ipc::Channel::<serde_json::Value>::new(move |_| {
                let _ = emitter.emit(ui_event, ());
                Ok(())
            });
            let args = serde_json::json!({ "event": event, "handler": channel });
            if let Err(e) = handle(app)
                .run_mobile_plugin_async::<serde_json::Value>("registerListener", args)
                .await
            {
                log::warn!("can't listen for widget taps: {e}");
                LISTENING.store(false, Ordering::SeqCst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::widget_data;
    use notter_core::NoteMeta;

    fn note(id: &str, folder: &str, updated: i64) -> NoteMeta {
        NoteMeta {
            id: id.into(),
            path: format!("{folder}/{id}.md"),
            folder: folder.into(),
            title: format!("Note {id}"),
            preview: format!("Text of {id}"),
            created: 0,
            updated,
            pinned: false,
            deleted: None,
            math: None,
            locked: false,
            flags: 0,
            mtime: 0,
            size: 0,
            hash: String::new(),
        }
    }

    fn ids(v: &serde_json::Value) -> Vec<&str> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|n| n["id"].as_str().unwrap())
            .collect()
    }

    /// The same cases as src/lib/widgetData.test.ts.
    #[test]
    fn like_the_app_sends_them() {
        let mut notes = [
            note("a", "", 10),
            note("b", "Work", 30),
            note("c", "Work/Meetings", 20),
            note("d", "Work", 40),
            note("e", "Personal", 5),
        ];
        notes[0].pinned = true;
        notes[3].deleted = Some(50);
        notes[4].pinned = true;
        notes[4].locked = true;
        notes[4].preview = "secret".into();
        let folders = vec!["Work".into(), "Personal".into(), "Work/Meetings".into()];
        let d = widget_data(notes.iter(), folders, &[], &Default::default());
        assert_eq!(ids(&d["pinned"]), ["a", "e"]);
        assert_eq!(ids(&d["recent"]), ["b", "c", "a", "e"]);
        assert_eq!(
            d["folders"],
            serde_json::json!(["Personal", "Work", "Work/Meetings"])
        );
        assert_eq!(d["byFolder"], serde_json::json!({}));
        assert_eq!(d["pinned"][1]["preview"], "");
        assert_eq!(d["pinned"][1]["locked"], true);

        let d = widget_data(notes.iter(), vec![], &["Work".into()], &Default::default());
        assert_eq!(ids(&d["byFolder"]["Work"]), ["b"]);

        // Folders hidden from All Notes: not in Pinned and Recent (subfolders too).
        let hidden = ["Work".to_string(), "Personal".to_string()].into();
        let d = widget_data(notes.iter(), vec![], &["Work".into()], &hidden);
        assert_eq!(ids(&d["pinned"]), ["a"]);
        assert_eq!(ids(&d["recent"]), ["a"]);
        assert_eq!(ids(&d["byFolder"]["Work"]), ["b"]);

        let many: Vec<NoteMeta> = (0..60).map(|i| note(&format!("n{i}"), "", i)).collect();
        let d = widget_data(many.iter(), vec![], &[], &Default::default());
        assert_eq!(d["recent"].as_array().unwrap().len(), 25);
    }
}
