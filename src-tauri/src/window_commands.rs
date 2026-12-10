// Which app commands each kind of window may call (Tauri's access control).
//
// build.rs turns these lists into the permission sets "main-window",
// "note-window" and "quick-note-window", which capabilities/*.json grant to
// the windows. A command missing from COMMANDS can't be called from any
// window, so a new command goes here as well as into `generate_handler!` in
// lib.rs (the tests in lib.rs check both lists, and the page's calls).
//
// (Plain comments only: build.rs includes this file with `include!`.)

/// Every command registered in `lib.rs`.
pub const COMMANDS: &[&str] = &[
    "bootstrap",
    "frontend_ready",
    "pick_notes_folder",
    "set_notes_folder",
    "open_settings",
    "update_settings",
    "list_notes",
    "read_note",
    "save_note",
    "create_note",
    "duplicate_note",
    "export_note",
    "print_page",
    "open_attachment",
    "read_attachment",
    "ai_status",
    "smart_status",
    "smart_install",
    "smart_remove",
    "smart_search",
    "addons_status",
    "addon_install",
    "addon_remove",
    "addon_css",
    "ai_install",
    "ai_remove",
    "ai_connect_claude_desktop",
    "scan_progress",
    "set_pinned",
    "set_note_math",
    "move_note",
    "trash_note",
    "restore_note",
    "purge_note",
    "empty_trash",
    "create_folder",
    "rename_folder",
    "set_folder_color",
    "set_folder_hidden",
    "move_folder",
    "delete_folder",
    "search",
    "save_attachment",
    "show_notes_folder",
    "export_zip",
    "import_folder",
    "check_for_update",
    "math_eval",
    "link_title",
    "export_zip_share",
    "import_folder_android",
    "sync_status",
    "sync_now",
    "sync_flush",
    "sync_secrets_saved",
    "sync_test",
    "sync_configure",
    "lock_status",
    "set_lock_password",
    "unlock_session",
    "lock_session",
    "lock_note",
    "read_locked_note",
    "save_locked_note",
    "remove_note_lock",
    "change_lock_password",
    "list_versions",
    "read_version",
    "read_locked_version",
    "restore_version",
    "deleted_notes_with_history",
    "list_tags",
    "notes_with_tag",
    "backlinks",
    "outgoing_links",
    "resolve_link",
    "rename_links",
    "capture_init",
    "capture_status",
    "capture_reregister",
    "capture_open",
    "capture_ready",
    "capture_close",
    "take_share",
    "background_status",
    "close_main_window",
    "open_note_window",
    "list_reminders",
    "calendar_reminders",
    "list_todos",
    "tick_todo",
    "backup_status",
    "backup_choose_folder",
    "backup_now",
    "biometric_status",
    "biometric_enable",
    "biometric_unlock",
    "biometric_disable",
    "reminder_permission",
    "background_sync_status",
    "allow_background_sync",
    "open_notification_settings",
    "take_reminder_tap",
    "widgets_update",
    "widget_sources",
    "take_widget_action",
    "unlocked_file_copy",
    "move_to_background",
    "system_insets",
    "set_secure_screen",
    "set_system_bars_dark",
    "sync_answer",
    "notes_place",
    "notes_place_access",
    "notes_place_move",
];

/// The Quick Note window (desktop): exactly what it uses.
pub const QUICK_NOTE: &[&str] = &[
    "capture_init",
    "capture_ready",
    "capture_close",
    "create_note",
];

/// Used only by the Quick Note window: the other windows don't get these.
pub const QUICK_NOTE_ONLY: &[&str] = &["capture_init", "capture_ready", "capture_close"];

/// Only for the main window: Settings (the notes folder, sync setup, add-ons,
/// the Quick Note shortcut, the lock password), updates, importing, and
/// Android's hand-offs (Android has only the main window). A note in its own
/// window opens Settings in the main window instead (`open_settings`).
pub const MAIN_ONLY: &[&str] = &[
    "pick_notes_folder",
    "set_notes_folder",
    "import_folder",
    "import_folder_android",
    "export_zip_share",
    "sync_secrets_saved",
    "sync_test",
    "sync_configure",
    "ai_status",
    "ai_install",
    "ai_remove",
    "ai_connect_claude_desktop",
    "addon_install",
    "addon_remove",
    "smart_install",
    "smart_remove",
    "capture_status",
    "capture_reregister",
    "background_status",
    "close_main_window",
    "change_lock_password",
    "check_for_update",
    "reminder_permission",
    "background_sync_status",
    "allow_background_sync",
    "open_notification_settings",
    "take_share",
    "take_reminder_tap",
    "take_widget_action",
    "widgets_update",
    "widget_sources",
    "move_to_background",
    "set_secure_screen",
    "set_system_bars_dark",
    "sync_answer",
    "notes_place",
    "notes_place_access",
    "notes_place_move",
];

/// The commands of a permission set: "main-window", "note-window" or "quick-note-window".
pub fn window_commands(set: &str) -> Vec<&'static str> {
    let not_in = |list: &[&str], c: &str| !list.contains(&c);
    match set {
        "main-window" => COMMANDS
            .iter()
            .copied()
            .filter(|c| not_in(QUICK_NOTE_ONLY, c))
            .collect(),
        "note-window" => COMMANDS
            .iter()
            .copied()
            .filter(|c| not_in(QUICK_NOTE_ONLY, c) && not_in(MAIN_ONLY, c))
            .collect(),
        "quick-note-window" => QUICK_NOTE.to_vec(),
        _ => Vec::new(),
    }
}

/// The permission sets, as a Tauri permission file (TOML).
pub fn permission_sets_toml() -> String {
    let sets = [
        (
            "main-window",
            "The main window (computers and phones): every command except the Quick Note window's own.",
        ),
        (
            "note-window",
            "A note in its own window: what the editor uses, not Settings, sync setup, add-on installs or updates.",
        ),
        (
            "quick-note-window",
            "The Quick Note window: load, save the note, close.",
        ),
    ];
    let mut out = String::from("# Generated by build.rs from src/window_commands.rs.\n");
    for (id, description) in sets {
        let permissions: Vec<String> = window_commands(id)
            .iter()
            .map(|c| format!("\"allow-{}\"", c.replace('_', "-")))
            .collect();
        out.push_str(&format!(
            "\n[[set]]\nidentifier = \"{id}\"\ndescription = \"{description}\"\npermissions = [{}]\n",
            permissions.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    fn manifest_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// The command names in `generate_handler![…]` in lib.rs.
    fn registered() -> BTreeSet<String> {
        let lib = read(&manifest_dir().join("src/lib.rs"));
        let start = lib.find("generate_handler![").expect("generate_handler!") + 18;
        let end = start + lib[start..].find(']').expect("]");
        lib[start..end]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.rsplit("::").next().unwrap_or(s).to_string())
            .collect()
    }

    #[test]
    fn every_registered_command_is_listed_once() {
        let listed: BTreeSet<String> = COMMANDS.iter().map(|c| c.to_string()).collect();
        assert_eq!(listed.len(), COMMANDS.len(), "a command is listed twice");
        let registered = registered();
        let missing: Vec<_> = registered.difference(&listed).collect();
        assert!(
            missing.is_empty(),
            "registered in lib.rs but missing from COMMANDS in src/window_commands.rs (no window could call them): {missing:?}"
        );
        let stale: Vec<_> = listed.difference(&registered).collect();
        assert!(
            stale.is_empty(),
            "listed but not registered in lib.rs: {stale:?}"
        );
        for c in QUICK_NOTE.iter().chain(QUICK_NOTE_ONLY).chain(MAIN_ONLY) {
            assert!(COMMANDS.contains(c), "{c} isn't a command");
        }
    }

    #[test]
    fn capabilities_grant_the_sets() {
        let caps = manifest_dir().join("capabilities");
        let load = |name: &str| -> serde_json::Value {
            serde_json::from_str(&read(&caps.join(name))).expect("JSON")
        };
        for (file, window, set) in [
            ("default.json", "main", "main-window"),
            ("note-windows.json", "note-*", "note-window"),
            ("capture.json", "capture", "quick-note-window"),
        ] {
            let cap = load(file);
            assert_eq!(cap["windows"], serde_json::json!([window]), "{file}");
            let perms = cap["permissions"].as_array().expect("permissions");
            assert!(perms.iter().any(|p| p == set), "{file} must grant {set}");
            // Each window gets one set: the other sets would widen it.
            for other in ["main-window", "note-window", "quick-note-window"] {
                if other != set {
                    assert!(!perms.iter().any(|p| p == other), "{file} grants {other}");
                }
            }
        }
        // The page shows no file dialogs itself any more (Rust does): no dialog permissions.
        for entry in std::fs::read_dir(&caps).unwrap().flatten() {
            assert!(
                !read(&entry.path()).contains("\"dialog:"),
                "{:?}",
                entry.path()
            );
        }
    }

    #[test]
    fn the_sets_differ_as_intended() {
        let main = window_commands("main-window");
        let note = window_commands("note-window");
        let quick = window_commands("quick-note-window");
        assert_eq!(quick, QUICK_NOTE.to_vec());
        for c in [
            "set_notes_folder",
            "sync_configure",
            "sync_test",
            "addon_install",
            "check_for_update",
        ] {
            assert!(main.contains(&c) && !note.contains(&c), "{c}");
            assert!(!quick.contains(&c), "{c}");
        }
        for c in [
            "save_note",
            "read_note",
            "open_settings",
            "save_attachment",
            "link_title",
        ] {
            assert!(main.contains(&c) && note.contains(&c), "{c}");
        }
        assert!(!main.contains(&"capture_init") && !note.contains(&"capture_close"));
        let toml = permission_sets_toml();
        assert!(toml.contains("identifier = \"note-window\""));
        assert!(toml.contains("\"allow-save-note\""));
    }

    // ---- what the page calls, window by window --------------------------------------

    /// The page's source files (not tests, not the browser preview's stand-in backend).
    fn page_files() -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if p.is_dir() {
                    walk(&p, out);
                } else if (name.ends_with(".ts") || name.ends_with(".svelte"))
                    && !name.ends_with(".test.ts")
                    && name != "mock.ts"
                    // Its wrappers name every command; what the page uses is `api.<method>`.
                    && name != "api.ts"
                {
                    out.push(p);
                }
            }
        }
        let mut out = Vec::new();
        walk(&manifest_dir().join("../src"), &mut out);
        assert!(out.len() > 20, "page sources not found");
        out
    }

    /// `api.<method>` in src/lib/api.ts -> the command it calls.
    fn api_methods() -> Vec<(String, String)> {
        let text = read(&manifest_dir().join("../src/lib/api.ts"));
        let start = text.find("export const api = {").expect("api object");
        let block = &text[start..];
        let block = &block[..block.find("\n}\n").expect("end of api object")];
        let mut out = Vec::new();
        let mut current: Option<String> = None;
        for line in block.lines().skip(1) {
            if let Some(rest) = line.strip_prefix("  ")
                && let Some((name, _)) = rest.split_once(':')
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric())
            {
                current = Some(name.to_string());
            }
            if let Some(name) = &current
                && let Some(cmd) = COMMANDS.iter().find(|c| line.contains(&format!("'{c}'")))
                && !out.iter().any(|(m, _)| m == name)
            {
                out.push((name.clone(), cmd.to_string()));
            }
        }
        assert!(out.len() > 60, "api.ts not understood: {out:?}");
        out
    }

    /// The commands a file calls: through `api.<method>`, or by name (`call('…')`).
    fn called_in(text: &str, api: &[(String, String)]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for c in COMMANDS {
            if text.contains(&format!("'{c}'")) || text.contains(&format!("\"{c}\"")) {
                out.insert(c.to_string());
            }
        }
        for (method, cmd) in api {
            let needle = format!("api.{method}");
            let mut rest = text;
            while let Some(i) = rest.find(&needle) {
                let after = rest[i + needle.len()..].chars().next();
                if !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.insert(cmd.clone());
                }
                rest = &rest[i + needle.len()..];
            }
        }
        out
    }

    fn calls_of(files: &[PathBuf], api: &[(String, String)]) -> BTreeSet<String> {
        files
            .iter()
            .flat_map(|f| called_in(&read(f), api))
            .collect()
    }

    fn named(files: &[PathBuf], names: &[&str]) -> Vec<PathBuf> {
        files
            .iter()
            .filter(|f| names.contains(&f.file_name().unwrap().to_string_lossy().as_ref()))
            .cloned()
            .collect()
    }

    /// Run only in the Quick Note window.
    const QUICK_NOTE_FILES: &[&str] = &["QuickCapture.svelte", "capture.ts"];
    /// Shown only in the main window (Settings, the folder list and note list,
    /// first start, Android's share sheet, reminder taps and widgets).
    const MAIN_WINDOW_FILES: &[&str] = &[
        "SettingsPanel.svelte",
        "AiSettings.svelte",
        "AddonSettings.svelte",
        "CaptureSettings.svelte",
        "LockSettings.svelte",
        "ReminderSettings.svelte",
        "TemplateSettings.svelte",
        "Welcome.svelte",
        "Sidebar.svelte",
        "SyncStatus.svelte",
        "NoteList.svelte",
        "BulkPanel.svelte",
        "receiveShare.ts",
        "backButton.ts",
        "androidScreen.svelte.ts",
        "SyncQuestion.svelte",
        "reminderTaps.ts",
        "widgets.svelte.ts",
        "AndroidFolderSettings.svelte",
        "notesPlace.ts",
    ];
    /// Called from shared code, but only from something a note's own window
    /// never shows or runs.
    const NOT_REACHED_IN_NOTE_WINDOWS: &[(&str, &str)] = &[
        (
            "set_notes_folder",
            "store.chooseFolder: Welcome and Settings",
        ),
        (
            "change_lock_password",
            "store.changeLockPassword: Settings > Lock",
        ),
        (
            "reminder_permission",
            "store.ensureNotifications: Android only",
        ),
        (
            "open_notification_settings",
            "store.ensureNotifications: Android only",
        ),
        (
            "background_sync_status",
            "BackgroundSyncSettings: Settings > Sync, Android only",
        ),
        (
            "allow_background_sync",
            "BackgroundSyncSettings: Settings > Sync, Android only",
        ),
        ("export_zip_share", "backup.ts: Android's share sheet"),
        (
            "check_for_update",
            "the command list hides it in note windows",
        ),
        (
            "close_main_window",
            "App.svelte: when the main window is closed",
        ),
    ];

    #[test]
    fn every_window_may_call_what_its_page_calls() {
        let api = api_methods();
        let files = page_files();
        let quick_files = named(&files, QUICK_NOTE_FILES);
        assert_eq!(quick_files.len(), QUICK_NOTE_FILES.len());
        let main_files: Vec<PathBuf> = files
            .iter()
            .filter(|f| !quick_files.contains(f))
            .cloned()
            .collect();
        let shared_files: Vec<PathBuf> = main_files
            .iter()
            .filter(|f| !named(&files, MAIN_WINDOW_FILES).contains(f))
            .cloned()
            .collect();

        // The Quick Note window: exactly its set.
        let quick: BTreeSet<String> = calls_of(&quick_files, &api);
        let allowed: BTreeSet<String> = window_commands("quick-note-window")
            .iter()
            .map(|c| c.to_string())
            .collect();
        assert_eq!(quick, allowed, "Quick Note window");

        // The main window: everything the page calls outside the Quick Note window.
        let main = calls_of(&main_files, &api);
        let allowed = window_commands("main-window");
        let missing: Vec<_> = main
            .iter()
            .filter(|c| !allowed.contains(&c.as_str()))
            .collect();
        assert!(missing.is_empty(), "the main window can't call {missing:?}");

        // Note windows: what shared code calls, except what only main-window UI reaches.
        let note = calls_of(&shared_files, &api);
        let allowed = window_commands("note-window");
        let missing: Vec<_> = note
            .iter()
            .filter(|c| !allowed.contains(&c.as_str()))
            .filter(|c| !NOT_REACHED_IN_NOTE_WINDOWS.iter().any(|(n, _)| n == c))
            .collect();
        assert!(missing.is_empty(), "note windows can't call {missing:?}");
        for (c, _) in NOT_REACHED_IN_NOTE_WINDOWS {
            assert!(
                !allowed.contains(c),
                "{c} is allowed in note windows after all"
            );
        }
    }
}
