//! App settings, stored as JSON in the app's data folder (never in the notes folder).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Where the notes live (desktop). `None` until the user picks one.
    pub notes_folder: Option<String>,
    /// Accent colour as a CSS hex value.
    pub accent: String,
    /// "system", "light" or "dark".
    pub theme: String,
    /// Global math toggle (each note can also turn math off).
    pub math_enabled: bool,
    /// Currency conversion in math (downloads daily rates).
    pub currency_enabled: bool,
    /// Shown in sync conflict copies.
    pub device_name: String,
    pub sidebar_collapsed: bool,
    pub list_collapsed: bool,
    /// Widths of the Folders and Notes columns in pixels (dragged by their edges).
    pub sidebar_width: u16,
    pub list_width: u16,
    /// Non-secret sync settings (secrets live in the OS keychain).
    pub sync: SyncSettings,
    /// Note list order: "updated", "created" or "title".
    pub sort_by: String,
    /// Oldest first / Z to A.
    pub sort_reverse: bool,
    /// Today / Previous 7 Days / … headers (date sorting only).
    pub group_by_date: bool,
    /// Folder icon colours of 0.6.0 and older. Since 0.6.1 they're kept with the
    /// notes (notter_core::folder_colors, synced); moved there when the notes
    /// folder opens (`AppState::move_folder_colors_to`).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub folder_colors: std::collections::BTreeMap<String, String>,
    /// Ctrl/Cmd+A: "progressive" (paragraph, then note, then everything) or "all".
    pub select_all: String,
    /// A web address pasted on its own becomes a link showing the page's title.
    pub link_titles: bool,
    /// Dates written in words or numbers get an underline that turns them
    /// into reminders, countdowns or "days since" (the editor's smart dates).
    pub smart_dates: bool,
    /// Heading outline next to the note.
    pub outline_visible: bool,
    /// Formatting bar: "simple" (list types and inserting behind one button
    /// each) or "full" (every button).
    pub toolbar: String,
    /// "left" or "right".
    pub outline_side: String,
    /// Patterns for /today, /time etc. (tokens like D MMM YYYY, HH:mm).
    pub date_format: String,
    pub time_format: String,
    /// 1 = Monday, 0 = Sunday (date picker).
    pub week_starts_on: u8,
    /// User-made slash commands.
    pub snippets: Vec<Snippet>,
    /// Searches kept in the sidebar (the ☆ in the search box).
    pub saved_searches: Vec<String>,
    /// A zip of every note once a day in a chosen folder (autobackup.rs).
    pub auto_backup: bool,
    /// AI add-on: let AI apps create and edit notes (not just read).
    pub ai_allow_edits: bool,
    /// Folder path ("Work › Meetings") above the open note.
    pub show_note_path: bool,
    /// Folder name on note list rows: "auto" (search results and All Notes), "always" or "never".
    pub list_folder_labels: String,
    /// Note text size in pixels (16 = normal).
    pub note_font_size: u8,
    /// One of the fonts in src/lib/fonts.ts ("system", "inter", "legible", "rounded",
    /// "serif", "lora", "handwriting", "mono"); anything else shows as "system".
    pub note_font: String,
    /// "narrow", "normal", "wide" or "full".
    pub note_width: String,
    /// Whole-app zoom (1.0 = 100 %).
    pub zoom: f32,
    /// Folders shown at the top of the sidebar.
    pub favorite_folders: Vec<String>,
    /// Quick Note (desktop): the system-wide shortcut, e.g. "CmdOrCtrl+Alt+N".
    pub capture_shortcut: String,
    /// The Quick Note shortcut is on.
    pub capture_enabled: bool,
    /// Folder for quick notes and for text shared from other apps ("" = top level).
    pub capture_folder: String,
    /// Desktop: closing the main window only hides it, and Notter stays in the
    /// system tray (menu bar on a Mac), so the Quick Note shortcut keeps working.
    pub keep_running: bool,
    /// Desktop: start Notter, hidden in the tray, when the user signs in to the
    /// computer. Only together with `keep_running`.
    pub open_at_login: bool,
    /// Daily note ("Today's Note"): the folder it goes in (created when needed).
    pub daily_folder: String,
    /// Daily note title, a date pattern like `date_format` ("Sunday, 29 November 2026").
    pub daily_title_format: String,
    /// Id of the template note for daily notes ("" = none).
    pub daily_template: String,
    /// Folder whose notes are templates ("New Note from Template…").
    pub templates_folder: String,
    /// Folder path -> id of the template its new notes start from. Follows
    /// folder renames and moves (see moveFolderSettings in store.svelte.ts).
    pub folder_templates: std::collections::BTreeMap<String, String>,
    /// Reminders (`⏰ 2026-12-01 09:00` in a note) pop up as system notifications.
    pub reminder_notifications: bool,
    /// Countdowns (`⏳ 2026-12-25 18:00`) pop up when they reach zero (with
    /// reminder notifications on).
    pub countdown_notifications: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Snippet {
    /// What you type after "/", e.g. "sig".
    pub trigger: String,
    /// Markdown to insert. May contain {date}, {time}, {datetime}, {cursor}.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncSettings {
    /// "none", "s3" or "webdav".
    pub provider: String,
    pub s3_endpoint: String,
    pub s3_bucket: String,
    pub s3_region: String,
    pub s3_access_key: String,
    pub s3_prefix: String,
    pub webdav_url: String,
    pub webdav_username: String,
    pub encryption: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notes_folder: None,
            accent: "#d9772b".into(),
            theme: "system".into(),
            math_enabled: true,
            currency_enabled: true,
            device_name: default_device_name(),
            sidebar_collapsed: false,
            list_collapsed: false,
            sidebar_width: 230,
            list_width: 320,
            sync: SyncSettings {
                provider: "none".into(),
                s3_region: "auto".into(),
                ..Default::default()
            },
            sort_by: "updated".into(),
            sort_reverse: false,
            group_by_date: true,
            folder_colors: Default::default(),
            select_all: "progressive".into(),
            link_titles: true,
            smart_dates: true,
            outline_visible: false,
            toolbar: "simple".into(),
            outline_side: "right".into(),
            date_format: "D MMM YYYY".into(),
            time_format: "HH:mm".into(),
            week_starts_on: 1,
            snippets: vec![Snippet {
                trigger: "meeting".into(),
                text: "## Meeting – {date}\n\n**Attendees:** \n\n**Notes**\n\n- {cursor}\n\n**Action items**\n\n- [ ] ".into(),
            }],
            saved_searches: Vec::new(),
            auto_backup: false,
            ai_allow_edits: false,
            show_note_path: true,
            list_folder_labels: "auto".into(),
            note_font_size: 16,
            note_font: "system".into(),
            note_width: "normal".into(),
            zoom: 1.0,
            favorite_folders: Vec::new(),
            capture_shortcut: crate::capture::DEFAULT_SHORTCUT.into(),
            capture_enabled: true,
            capture_folder: String::new(),
            keep_running: true,
            open_at_login: false,
            daily_folder: "Daily".into(),
            daily_title_format: "dddd, D MMMM YYYY".into(),
            daily_template: String::new(),
            templates_folder: "Templates".into(),
            folder_templates: Default::default(),
            reminder_notifications: true,
            countdown_notifications: true,
        }
    }
}

fn default_device_name() -> String {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match name {
        Some(n) => n,
        None if cfg!(target_os = "android") => "Android".into(),
        None => "This device".into(),
    }
}

impl Settings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(Self::path(data_dir))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self).expect("settings serialize");
        notter_core::library::atomic_write(&Self::path(data_dir), json.as_bytes())
    }

    /// Applies a partial update coming from the UI (only known fields change).
    pub fn merged(&self, patch: serde_json::Value) -> Result<Self, String> {
        let mut current = serde_json::to_value(self).map_err(|e| e.to_string())?;
        merge_json(&mut current, patch);
        let mut next: Self = serde_json::from_value(current).map_err(|e| e.to_string())?;
        // Opening at sign-in starts Notter in the tray, which needs `keep_running`.
        if !next.keep_running {
            next.open_at_login = false;
        }
        Ok(next)
    }
}

fn merge_json(target: &mut serde_json::Value, patch: serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(t), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                // null removes a key (e.g. a folder colour); missing fields fall back to defaults.
                if v.is_null() {
                    t.remove(&k);
                    continue;
                }
                match t.get_mut(&k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        merge_json(existing, v)
                    }
                    _ => {
                        t.insert(k, v);
                    }
                }
            }
        }
        (t, p) => *t = p,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_patch_keeps_other_fields() {
        let s = Settings::default();
        let s2 = s
            .merged(serde_json::json!({ "accent": "#ff0000", "sync": { "provider": "s3" } }))
            .unwrap();
        assert_eq!(s2.accent, "#ff0000");
        assert_eq!(s2.sync.provider, "s3");
        assert_eq!(s2.sync.s3_region, "auto");
        assert_eq!(s2.theme, "system");
        let s3 = s2
            .merged(serde_json::json!({ "folderColors": { "Work": "#ff0000", "Home": "#00ff00" } }))
            .unwrap();
        let s4 = s3
            .merged(serde_json::json!({ "folderColors": { "Work": null }, "notesFolder": null }))
            .unwrap();
        assert_eq!(s4.folder_colors.len(), 1);
        assert_eq!(
            s4.folder_colors.get("Home").map(String::as_str),
            Some("#00ff00")
        );
        assert_eq!(s4.notes_folder, None);
    }

    #[test]
    fn older_settings_get_quick_note_defaults() {
        let s: Settings = serde_json::from_str(r##"{ "accent": "#ff0000" }"##).unwrap();
        assert_eq!(s.capture_shortcut, "CmdOrCtrl+Alt+N");
        assert!(s.capture_enabled);
        assert_eq!(s.capture_folder, "");
        let s2 = s
            .merged(serde_json::json!({ "captureEnabled": false, "captureFolder": "Inbox" }))
            .unwrap();
        assert!(!s2.capture_enabled);
        assert_eq!(s2.capture_folder, "Inbox");
    }

    #[test]
    fn older_settings_get_daily_note_and_template_defaults() {
        let s: Settings = serde_json::from_str(r##"{ "accent": "#ff0000" }"##).unwrap();
        assert_eq!(s.daily_folder, "Daily");
        assert_eq!(s.daily_title_format, "dddd, D MMMM YYYY");
        assert_eq!(s.daily_template, "");
        assert_eq!(s.templates_folder, "Templates");
        assert!(s.folder_templates.is_empty());
        // Per-folder templates merge like folder colours: null removes one.
        let s2 = s
            .merged(serde_json::json!({ "folderTemplates": { "Work": "01A", "Home": "01B" } }))
            .unwrap();
        let s3 = s2
            .merged(serde_json::json!({ "folderTemplates": { "Work": null, "Job": "01A" } }))
            .unwrap();
        let keys: Vec<&str> = s3.folder_templates.keys().map(String::as_str).collect();
        assert_eq!(keys, ["Home", "Job"]);
        assert_eq!(s3.folder_templates["Job"], "01A");
    }

    #[test]
    fn reminder_notifications_are_on_by_default() {
        let s: Settings = serde_json::from_str(r##"{ "accent": "#ff0000" }"##).unwrap();
        assert!(s.reminder_notifications);
        let off = s
            .merged(serde_json::json!({ "reminderNotifications": false }))
            .unwrap();
        assert!(!off.reminder_notifications);
        assert!(s.countdown_notifications);
    }

    #[test]
    fn link_titles_are_on_by_default() {
        let s: Settings = serde_json::from_str(r##"{ "accent": "#ff0000" }"##).unwrap();
        assert!(s.link_titles);
        let off = s
            .merged(serde_json::json!({ "linkTitles": false }))
            .unwrap();
        assert!(!off.link_titles);
    }

    #[test]
    fn open_at_login_needs_keep_running() {
        let s: Settings = serde_json::from_str(r##"{ "accent": "#ff0000" }"##).unwrap();
        assert!(s.keep_running);
        assert!(!s.open_at_login);
        let on = s
            .merged(serde_json::json!({ "openAtLogin": true }))
            .unwrap();
        assert!(on.keep_running && on.open_at_login);
        // Turning "keep running" off turns "open at sign-in" off too…
        let off = on
            .merged(serde_json::json!({ "keepRunning": false }))
            .unwrap();
        assert!(!off.keep_running && !off.open_at_login);
        // …and it can't be turned on alone.
        let still_off = off
            .merged(serde_json::json!({ "openAtLogin": true }))
            .unwrap();
        assert!(!still_off.open_at_login);
    }
}
