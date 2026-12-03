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

/// The secure store was set up in this process (Android: it then no longer
/// needs the Android context, see background_sync.rs).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn store_ready() -> bool {
    SECURE.get().is_some()
}

/// Sets up the secure store once (true: it's there).
pub fn init_store() -> bool {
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

/// Writes `data` to `path` atomically (a temporary file next to it, then
/// renamed over it), like `notter_core::library::atomic_write`. With `mode`
/// (Linux, macOS, Android) the temporary file has those permissions from the
/// moment it is created, so the contents are never readable by others, not
/// even briefly. Windows: files get the folder's permissions (your profile).
pub fn write_with_mode(path: &Path, data: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = dir.join(format!(".notter-{}-{nanos}.tmp", std::process::id()));
        let result = (|| {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode & 0o777)
                .open(&tmp)?;
            // The umask may have taken bits away; set exactly what was asked.
            f.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))?;
            f.write_all(data)?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return result;
    }
    let _ = mode;
    notter_core::library::atomic_write(path, data)
}

/// Makes the app's data folder private to this user (Linux, macOS): it holds
/// the settings, version history, search indexes and, without a keychain,
/// the sync password file. Only takes rights away, never adds any.
pub fn make_private_dir(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(md) = std::fs::metadata(dir) {
            let mode = md.permissions().mode();
            if mode & 0o077 != 0 {
                let _ =
                    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode & !0o077));
            }
        }
    }
    let _ = dir;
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
        // Readable only by you from the moment it exists (not made private
        // after it was written).
        write_with_mode(&self.fallback, json.as_bytes(), Some(0o600)).map_err(|e| e.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("notter-secrets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_private_from_the_start() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = temp_dir("mode");
        let p = dir.join("secrets.json");
        write_with_mode(&p, b"{\"k\":\"v\"}", Some(0o600)).unwrap();
        assert_eq!(mode(&p), 0o600);
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"k\":\"v\"}");
        // Replacing keeps it private, and no temporary file is left behind.
        write_with_mode(&p, b"{}", Some(0o600)).unwrap();
        assert_eq!(mode(&p), 0o600);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // Another mode is kept exactly (the umask can't take bits away).
        let q = dir.join("config.json");
        write_with_mode(&q, b"{}", Some(0o664)).unwrap();
        assert_eq!(mode(&q), 0o664);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn data_folder_becomes_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        make_private_dir(&dir);
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_a_mode_it_is_a_normal_atomic_write() {
        let dir = temp_dir("plain");
        let p = dir.join("x.json");
        write_with_mode(&p, b"1", None).unwrap();
        write_with_mode(&p, b"2", None).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"2");
        let _ = std::fs::remove_dir_all(dir);
    }
}
