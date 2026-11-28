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
    /// Non-secret sync settings (secrets live in the OS keychain).
    pub sync: SyncSettings,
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
            sync: SyncSettings {
                provider: "none".into(),
                s3_region: "auto".into(),
                ..Default::default()
            },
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
        serde_json::from_value(current).map_err(|e| e.to_string())
    }
}

fn merge_json(target: &mut serde_json::Value, patch: serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(t), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                match t.get_mut(&k) {
                    Some(existing) if existing.is_object() && v.is_object() => merge_json(existing, v),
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
    }
}
