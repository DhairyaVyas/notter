//! Sync passwords and keys live in the system's secure credential store, never
//! in the settings file: Windows Credential Manager, macOS Keychain, the Linux
//! Secret Service, or the Android Keystore.
//!
//! If no secure store is available (e.g. a minimal Linux without a keyring),
//! secrets fall back to a file in the app's data folder readable only by you.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static SECURE: OnceLock<bool> = OnceLock::new();

fn init_store() -> bool {
    *SECURE.get_or_init(|| {
        #[cfg(target_os = "windows")]
        let store =
            windows_native_keyring_store::Store::new().map(|s| keyring_core::set_default_store(s));
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new()
            .map(|s| keyring_core::set_default_store(s));
        #[cfg(target_os = "linux")]
        let store = zbus_secret_service_keyring_store::Store::new()
            .map(|s| keyring_core::set_default_store(s));
        #[cfg(target_os = "android")]
        let store =
            android_native_keyring_store::Store::new().map(|s| keyring_core::set_default_store(s));
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        let store: Result<(), String> = Err("no secure store on this platform".into());
        match store {
            Ok(()) => true,
            Err(e) => {
                log::warn!(
                    "secure credential store unavailable ({e}); using a private file instead"
                );
                false
            }
        }
    })
}

pub struct Secrets {
    service: String,
    fallback: PathBuf,
}

impl Secrets {
    pub fn new(service: &str, data_dir: &Path) -> Self {
        Self {
            service: service.to_string(),
            fallback: data_dir.join("secrets.json"),
        }
    }

    fn entry(&self, key: &str) -> Option<keyring_core::Entry> {
        if !init_store() {
            return None;
        }
        keyring_core::Entry::new(&self.service, key).ok()
    }

    fn read_file(&self) -> HashMap<String, String> {
        std::fs::read_to_string(&self.fallback)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn write_file(&self, map: &HashMap<String, String>) -> Result<(), String> {
        let json = serde_json::to_string(map).map_err(|e| e.to_string())?;
        notter_core::library::atomic_write(&self.fallback, json.as_bytes())
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&self.fallback, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<String> {
        if let Some(e) = self.entry(key) {
            if let Ok(v) = e.get_password() {
                return Some(v);
            }
        }
        self.read_file().get(key).cloned()
    }

    pub fn set(&self, key: &str, value: &str) -> Result<(), String> {
        if let Some(e) = self.entry(key) {
            if e.set_password(value).is_ok() {
                // Make sure no stale copy remains in the fallback file.
                let mut map = self.read_file();
                if map.remove(key).is_some() {
                    self.write_file(&map)?;
                }
                return Ok(());
            }
        }
        let mut map = self.read_file();
        map.insert(key.to_string(), value.to_string());
        self.write_file(&map)
    }

    pub fn delete(&self, key: &str) {
        if let Some(e) = self.entry(key) {
            let _ = e.delete_credential();
        }
        let mut map = self.read_file();
        if map.remove(key).is_some() {
            let _ = self.write_file(&map);
        }
    }
}
